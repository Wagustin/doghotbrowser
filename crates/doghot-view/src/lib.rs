use doghot_proto::{Element, Rect, RestState, State, TextBlock, View};
use serde_json::Value;

mod delta;
mod roles;
mod snapshot;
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
    let metrics = cdp
        .call(session, "Page.getLayoutMetrics", serde_json::json!({}))
        .await?;
    let width = number(&metrics, &["cssVisualViewport", "clientWidth"]).unwrap_or(1280.0);
    let height = number(&metrics, &["cssVisualViewport", "clientHeight"]).unwrap_or(800.0);
    let scale = number(&metrics, &["cssVisualViewport", "scale"]).unwrap_or(1.0);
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
    let (elements, text) = snapshot::parse(&snapshot, width, height, snapshot_x, snapshot_y);
    let mut view = View {
        id,
        timestamp: String::new(),
        screen_width: width as u32,
        screen_height: height as u32,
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
        assert!(marks_svg(&view).contains("<rect"));
    }
}
