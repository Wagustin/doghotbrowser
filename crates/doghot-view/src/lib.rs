use doghot_proto::{RestState, View};
use serde_json::Value;

mod delta;
mod dom;
mod element;
mod idmap;
mod markdown;
mod occlude;
mod roles;
mod snapshot;
mod text;
pub use delta::{apply_budget, delta, marks_svg};
pub use idmap::IdMap;
pub use markdown::to_markdown;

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
    capture_with_ids(cdp, session, id, &mut IdMap::default()).await
}

pub async fn capture_with_ids<C: CdpCall>(
    cdp: &C,
    session: Option<&str>,
    id: u64,
    ids: &mut IdMap,
) -> Result<View> {
    capture_with_options(cdp, session, id, ids, false).await
}

pub async fn capture_with_options<C: CdpCall>(
    cdp: &C,
    session: Option<&str>,
    id: u64,
    ids: &mut IdMap,
    full_page: bool,
) -> Result<View> {
    let (snapshot_res, window_res, metrics_res) = tokio::join!(
        cdp.call(
            session,
            "DOMSnapshot.captureSnapshot",
            serde_json::json!({
                "computedStyles": ["position", "visibility", "opacity", "pointer-events", "overflow"],
                "includePaintOrder": true
            }),
        ),
        cdp.call(session, "Browser.getWindowForTarget", serde_json::json!({})),
        cdp.call(session, "Page.getLayoutMetrics", serde_json::json!({})),
    );
    let snapshot = snapshot_res?;
    let window = match window_res {
        Ok(window) => Some(window),
        Err(error) => {
            eprintln!("Could not get Chromium window bounds: {error}");
            None
        }
    };
    let metrics = metrics_res?;
    let viewport_width = number(&metrics, &["cssVisualViewport", "clientWidth"]).unwrap_or(1280.0);
    let viewport_height = number(&metrics, &["cssVisualViewport", "clientHeight"]).unwrap_or(800.0);
    let scroll_x = number(&metrics, &["cssVisualViewport", "pageX"]).unwrap_or(0.0);
    let scroll_y = number(&metrics, &["cssVisualViewport", "pageY"]).unwrap_or(0.0);
    let snapshot_x = snapshot
        .pointer("/documents/0/scrollOffsetX")
        .and_then(Value::as_f64)
        .unwrap_or(scroll_x);
    let snapshot_y = snapshot
        .pointer("/documents/0/scrollOffsetY")
        .and_then(Value::as_f64)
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
        full_page,
    };
    let mut parsed = snapshot::parse_snapshot(&snapshot, &geometry);
    ids.assign(&parsed.doc_url, &mut parsed.elements);
    let scroll_height = if parsed.content_height > 0 {
        parsed.content_height
    } else {
        number(&metrics, &["cssContentSize", "height"])
            .unwrap_or(0.0)
            .max(0.0) as u32
    };
    Ok(View {
        id,
        timestamp: String::new(),
        screen_width: screen_width as u32,
        screen_height: screen_height as u32,
        state: RestState::Active,
        focus: None,
        scroll_x: snapshot_x as i32,
        scroll_y: snapshot_y as i32,
        scroll_height,
        url: parsed.doc_url,
        title: parsed.doc_title,
        tabs: Vec::new(),
        elements: parsed.elements.into_iter().map(|(_, el)| el).collect(),
        text: parsed.text,
        dialog: parsed.dialog,
        pending: None,
    })
}

fn number(value: &Value, path: &[&str]) -> Option<f64> {
    path.iter().try_fold(value, |v, key| v.get(*key))?.as_f64()
}

/// Inverse of the view's screen mapping: screen pixels to viewport CSS pixels, which is what
/// CDP hit testing expects.
pub fn screen_to_css(window: &Value, metrics: &Value, x: i32, y: i32) -> (i32, i32) {
    let (off_x, off_y) = screen_origin(window, metrics);
    let zoom = number(metrics, &["cssVisualViewport", "zoom"])
        .unwrap_or(1.0)
        .max(0.1);
    let css = |v: i32| (f64::from(v) / zoom).round() as i32;
    (css(x - off_x), css(y - off_y))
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
#[path = "lib_tests.rs"]
mod tests;
