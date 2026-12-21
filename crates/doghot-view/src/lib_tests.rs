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
    assert!(view.scroll_height > 0);
    assert!(marks_svg(&view).contains("<rect"));
}

#[test]
fn missing_window_bounds_use_zero_origin() {
    assert_eq!(
        screen_origin(&serde_json::json!({}), &serde_json::json!({})),
        (0, 0)
    );
}

#[test]
fn pre_text_block_preserves_500_chars_while_p_caps_at_320() {
    let pre = "a".repeat(500);
    let para = "b".repeat(500);
    let snap = serde_json::json!({
        "strings": ["", "PRE", "P", pre, para],
        "documents": [{
            "documentURL": 0,
            "title": 0,
            "nodes": {
                "parentIndex": [-1, -1, 0, 1],
                "nodeType": [1, 1, 3, 3],
                "nodeName": [1, 2, 0, 0],
                "nodeValue": [0, 0, 3, 4]
            },
            "layout": {
                "nodeIndex": [2, 3],
                "bounds": [[0, 0, 400, 100], [0, 120, 400, 100]]
            }
        }]
    });
    let geometry = snapshot::Geometry {
        width: 1280.0,
        height: 800.0,
        scroll_x: 0.0,
        scroll_y: 0.0,
        zoom: 1.0,
        off_x: 0,
        off_y: 0,
        full_page: false,
    };
    let parsed = snapshot::parse_snapshot(&snap, &geometry);
    let pre_block = parsed.text.iter().find(|b| b.role == "pre").unwrap();
    let p_block = parsed.text.iter().find(|b| b.role == "p").unwrap();
    assert_eq!(pre_block.text.chars().count(), 500);
    assert_eq!(p_block.text.chars().count(), 320);
}

#[test]
fn screen_to_css_removes_browser_chrome() {
    let window = serde_json::json!({"bounds": {"left": 0, "top": 0, "height": 800}});
    let metrics = serde_json::json!({"cssLayoutViewport": {"clientHeight": 713}});
    assert_eq!(
        super::screen_to_css(&window, &metrics, 100, 295),
        (100, 208)
    );
}
