use super::*;
use serde_json::json;

#[test]
fn masks_non_empty_password_input_value() {
    let strings = vec![
        json!(""),
        json!("INPUT"),
        json!("type"),
        json!("password"),
        json!("aria-label"),
        json!("Clave"),
        json!("super-secret"),
    ];
    let doc = json!({
        "nodes": {
            "nodeType": [1],
            "nodeName": [1],
            "attributes": [[2, 3, 4, 5]],
            "parentIndex": [-1],
            "inputValue": {"index": [0], "value": [6]},
            "textValue": {"index": [], "value": []},
            "optionSelected": {"index": []}
        },
        "layout": {
            "nodeIndex": [0],
            "bounds": [[10, 20, 120, 24]]
        }
    });
    let geom = Geometry {
        width: 1280.0,
        height: 800.0,
        scroll_x: 0.0,
        scroll_y: 0.0,
        zoom: 1.0,
        off_x: 0,
        off_y: 0,
    };
    let (els, _) = parse(&json!({"documents": [doc], "strings": strings}), &geom);
    assert_eq!(els.len(), 1);
    assert_eq!(els[0].value.as_deref(), Some("••••••"));
}
