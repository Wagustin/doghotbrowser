use doghot_proto::{Delta, Element, Rect, RestState, State, TextBlock, View};
use serde_json::Value;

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
    let mut elements = Vec::new();
    let mut text = Vec::new();
    parse_snapshot(
        &snapshot,
        Viewport {
            width,
            height,
            scale,
            scroll_x,
            scroll_y,
        },
        &mut elements,
        &mut text,
    );
    let mut view = View {
        id,
        timestamp: String::new(),
        screen_width: (width * scale) as u32,
        screen_height: (height * scale) as u32,
        state: RestState::Active,
        focus: None,
        scroll_x: scroll_x as i32,
        scroll_y: scroll_y as i32,
        scroll_height: 0,
        tabs: Vec::new(),
        elements,
        text,
        dialog: None,
        pending: None,
    };
    view.elements.sort_by_key(|e| (e.rect.y, e.rect.x));
    Ok(view)
}

fn number(value: &Value, path: &[&str]) -> Option<f64> {
    path.iter().try_fold(value, |v, key| v.get(*key))?.as_f64()
}

struct Viewport {
    width: f64,
    height: f64,
    scale: f64,
    scroll_x: f64,
    scroll_y: f64,
}

fn parse_snapshot(
    value: &Value,
    viewport: Viewport,
    elements: &mut Vec<Element>,
    text: &mut Vec<TextBlock>,
) {
    let Some(nodes) = value.pointer("/documents/0/nodes") else {
        return;
    };
    let Some(backend_ids) = nodes.get("backendNodeId").and_then(Value::as_array) else {
        return;
    };
    let roles = nodes.get("role").and_then(Value::as_array);
    let names = nodes.get("textValue").and_then(Value::as_array);
    let Some(layout) = value.pointer("/documents/0/layout") else {
        return;
    };
    let Some(node_indices) = layout.get("nodeIndex").and_then(Value::as_array) else {
        return;
    };
    let Some(bounds) = layout.get("bounds").and_then(Value::as_array) else {
        return;
    };
    for (index, rect_value) in node_indices.iter().zip(bounds) {
        let Some(i) = index.as_u64().map(|n| n as usize) else {
            continue;
        };
        let Some(rect) = rect_value.as_array() else {
            continue;
        };
        if rect.len() < 4 {
            continue;
        }
        let x = rect[0].as_f64().unwrap_or(0.0);
        let y = rect[1].as_f64().unwrap_or(0.0);
        let w = rect[2].as_f64().unwrap_or(0.0);
        let h = rect[3].as_f64().unwrap_or(0.0);
        if x + w <= 0.0 || y + h <= 0.0 || x >= viewport.width || y >= viewport.height {
            continue;
        }
        let role = roles
            .and_then(|v| v.get(i))
            .and_then(Value::as_str)
            .unwrap_or("text");
        let name = names
            .and_then(|v| v.get(i))
            .and_then(Value::as_str)
            .unwrap_or("");
        if [
            "button",
            "link",
            "textbox",
            "searchbox",
            "checkbox",
            "radio",
            "combobox",
            "tab",
        ]
        .contains(&role)
        {
            let id = elements.len() as u32 + 1;
            let bx = (x + viewport.scroll_x) * viewport.scale;
            let by = (y + viewport.scroll_y) * viewport.scale;
            elements.push(Element {
                id,
                role: role.into(),
                name: if name.is_empty() {
                    "(sin nombre)".into()
                } else {
                    name.into()
                },
                rect: Rect {
                    x: bx as i32,
                    y: by as i32,
                    width: (w * viewport.scale) as u32,
                    height: (h * viewport.scale) as u32,
                },
                states: Vec::<State>::new(),
                value: None,
            });
        } else if !name.trim().is_empty() {
            text.push(TextBlock {
                x: ((x + viewport.scroll_x) * viewport.scale) as i32,
                y: ((y + viewport.scroll_y) * viewport.scale) as i32,
                role: role.into(),
                text: name.into(),
            });
        }
        let _ = backend_ids;
    }
}

pub fn delta(previous: &View, current: &View) -> Delta {
    let old: std::collections::BTreeMap<_, _> =
        previous.elements.iter().map(|e| (e.id, e)).collect();
    let new: std::collections::BTreeMap<_, _> =
        current.elements.iter().map(|e| (e.id, e)).collect();
    Delta {
        added: new
            .iter()
            .filter(|(id, _)| !old.contains_key(id))
            .map(|(_, e)| (*e).clone())
            .collect(),
        removed: old
            .keys()
            .filter(|id| !new.contains_key(id))
            .copied()
            .collect(),
        changed: new
            .iter()
            .filter(|(id, e)| old.get(id).is_some_and(|prev| *prev != **e))
            .map(|(_, e)| (*e).clone())
            .collect(),
        state: current.state.clone(),
        pending: current.pending.clone(),
    }
}

pub fn apply_budget(view: &mut View, budget: usize) {
    while view.to_lines().chars().count() > budget && !view.text.is_empty() {
        view.text.pop();
    }
    while view.to_lines().chars().count() > budget && !view.elements.is_empty() {
        view.elements.pop();
    }
}

pub fn marks_svg(view: &View) -> String {
    view.to_svg()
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
                    include_str!("../tests/fixtures/dom-snapshot.json")
                }
                _ => include_str!("../tests/fixtures/layout-metrics.json"),
            };
            serde_json::from_str(raw).map_err(|e| Error::Cdp(e.to_string()))
        }
    }
    #[tokio::test]
    async fn maps_snapshot_boxes_to_scaled_screen_coordinates() {
        let view = capture(&Mock, None, 1).await.unwrap();
        assert_eq!(view.elements.len(), 1);
        assert_eq!(view.elements[0].rect.x, 125);
        assert_eq!(view.elements[0].rect.y, 270);
        assert!(marks_svg(&view).contains("<rect"));
    }
}
