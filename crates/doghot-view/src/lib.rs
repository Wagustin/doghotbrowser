use doghot_proto::{RestState, View};
use serde_json::Value;

mod delta;
mod roles;
mod snapshot;
mod text;
pub use delta::{apply_budget, delta, marks_svg};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("CDP call failed: {0}")]
    Cdp(String),
}

#[async_trait::async_trait]
pub trait CdpCall: Send + Sync {
    async fn call(&self, session: Option<&str>, method: &str, params: Value) -> Result<Value>;
}

pub async fn capture<C: CdpCall>(cdp: &C, session: Option<&str>, id: u64) -> Result<View> {
    let snapshot = cdp
        .call(
            session,
            "DOMSnapshot.captureSnapshot",
            serde_json::json!({"computedStyles": [], "includePaintOrder": false}),
        )
        .await?;
    let window = match cdp
        .call(session, "Browser.getWindowForTarget", serde_json::json!({}))
        .await
    {
        Ok(window) => Some(window),
        Err(error) => {
            eprintln!("Could not get Chromium window bounds: {error}");
            None
        }
    };
    let metrics = cdp
        .call(session, "Page.getLayoutMetrics", serde_json::json!({}))
        .await?;
    let viewport_width = number(&metrics, &["cssVisualViewport", "clientWidth"]).unwrap_or(1280.0);
    let viewport_height = number(&metrics, &["cssVisualViewport", "clientHeight"]).unwrap_or(800.0);
    let scroll_x = number(&metrics, &["cssVisualViewport", "pageX"]).unwrap_or(0.0);
    let scroll_y = number(&metrics, &["cssVisualViewport", "pageY"]).unwrap_or(0.0);
    let snapshot_x = number(&snapshot, &["documents", "0", "scrollOffsetX"])
        .or_else(|| {
            snapshot
                .pointer("/documents/0/scrollOffsetX")
                .and_then(Value::as_f64)
        })
        .unwrap_or(scroll_x);
    let snapshot_y = number(&snapshot, &["documents", "0", "scrollOffsetY"])
        .or_else(|| {
            snapshot
                .pointer("/documents/0/scrollOffsetY")
                .and_then(Value::as_f64)
        })
        .unwrap_or(scroll_y);
    let (off_x, off_y) = window
        .as_ref()
        .map(|w| screen_origin(w, &metrics))
        .unwrap_or((0, 0));
    let screen_width = window
        .as_ref()
        .and_then(|w| number(w, &["bounds", "width"]))
        .unwrap_or(viewport_width);
    let screen_height = window
        .as_ref()
        .and_then(|w| number(w, &["bounds", "height"]))
        .unwrap_or(viewport_height);
    let zoom = number(&metrics, &["cssVisualViewport", "zoom"]).unwrap_or(1.0);
    let geometry = snapshot::Geometry {
        width: viewport_width,
        height: viewport_height,
        scroll_x: snapshot_x,
        scroll_y: snapshot_y,
        zoom,
        off_x,
        off_y,
    };
    let (elements, text) = snapshot::parse(&snapshot, &geometry);
    let view = View {
        id,
        timestamp: String::new(),
        screen_width: screen_width as u32,
        screen_height: screen_height as u32,
        state: RestState::Active,
        focus: None,
        scroll_x: snapshot_x as i32,
        scroll_y: snapshot_y as i32,
        scroll_height: 0,
        tabs: Vec::new(),
        elements,
        text,
        dialog: None,
        pending: None,
    };
    Ok(view)
}

fn number(value: &Value, path: &[&str]) -> Option<f64> {
    path.iter().try_fold(value, |v, key| v.get(*key))?.as_f64()
}

fn screen_origin(window: &Value, metrics: &Value) -> (i32, i32) {
    let bounds = &window["bounds"];
    let (Some(left), Some(top), Some(height), Some(viewport_height)) = (
        bounds["left"].as_i64(),
        bounds["top"].as_i64(),
        bounds["height"].as_i64(),
        number(metrics, &["cssLayoutViewport", "clientHeight"]),
    ) else {
        eprintln!("Chromium window bounds or layout viewport height are missing");
        return (0, 0);
    };
    let off_y = top + height - viewport_height.round() as i64;
    if off_y < 0 || off_y > height / 2 {
        eprintln!("Chromium viewport origin is outside expected window bounds: y={off_y}");
        return (0, 0);
    }
    (left as i32, off_y as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Mock;
    #[async_trait::async_trait]
    impl CdpCall for Mock {
        async fn call(&self, _: Option<&str>, method: &str, _: Value) -> Result<Value> {
            let raw = match method {
                "DOMSnapshot.captureSnapshot" => {
                    include_str!("../tests/fixtures/real_snapshot.json")
                }
                "Browser.getWindowForTarget" => {
                    r#"{"windowId":1,"bounds":{"left":0,"top":0,"width":1280,"height":800,"windowState":"normal"}}"#
                }
                _ => include_str!("../tests/fixtures/layout-metrics.json"),
            };
            serde_json::from_str(raw).map_err(|e| Error::Cdp(e.to_string()))
        }
    }
    #[tokio::test]
    async fn parses_real_dom_snapshot_elements_and_text() {
        let view = capture(&Mock, None, 1).await.unwrap();
        for (role, name) in [
            ("link", "Ownership link"),
            ("button", "Go now"),
            ("textbox", "Notes"),
            ("combobox", ""),
            ("textbox", "Mensaje"),
            ("heading", "Titulo"),
        ] {
            assert!(
                view.elements
                    .iter()
                    .any(|e| e.role == role && (name.is_empty() || e.name == name)),
                "missing {role} {name:?}: {:?}",
                view.elements
            );
        }
        assert!(view
            .elements
            .iter()
            .all(|e| e.rect.width > 0 && e.rect.height > 0));
        assert!(view
            .text
            .iter()
            .any(|block| block.role == "h1" && block.text == "Titulo"));
        assert!(view.text.iter().any(|block| block.role == "p"));
        assert!(view
            .text
            .iter()
            .any(|block| block.role == "pre" && block.text.contains("\"mousemove\"")));
        let message = view.elements.iter().find(|e| e.name == "Mensaje").unwrap();
        assert_eq!(
            (
                message.rect.x,
                message.rect.y,
                message.rect.width,
                message.rect.height
            ),
            (66, 96, 185, 21)
        );
        assert_eq!((view.screen_width, view.screen_height), (1280, 800));
        assert!(marks_svg(&view).contains("<rect"));
    }

    #[test]
    fn missing_window_bounds_use_zero_origin() {
        assert_eq!(
            screen_origin(&serde_json::json!({}), &serde_json::json!({})),
            (0, 0)
        );
    }
}
