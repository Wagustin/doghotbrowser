use crate::snapshot::{parse_snapshot, Geometry};
use serde_json::json;

fn geom(full_page: bool) -> Geometry {
    Geometry {
        width: 1280.0,
        height: 800.0,
        scroll_x: 0.0,
        scroll_y: 0.0,
        zoom: 1.0,
        off_x: 0,
        off_y: 0,
        full_page,
    }
}

#[test]
fn merges_inline_link_and_strong_into_paragraph_and_skips_standalone_link() {
    let strings = json!([
        "",
        "P",
        "A",
        "STRONG",
        "Reporte del",
        "Senamhi",
        "y",
        "31 °C",
        ".",
        "Card link",
        "Mí\u{00ad}nimo\u{200B}!",
        "HEADER",
        "Menu bar",
        "H1",
        "Titular"
    ]);
    let doc = json!({
        "nodes": {
            "nodeType": [1, 3, 1, 3, 3, 1, 3, 3, 1, 3, 1, 3, 1, 3, 1, 3],
            "nodeName": [1, 0, 2, 0, 0, 3, 0, 0, 2, 0, 1, 0, 11, 0, 13, 0],
            "attributes": [[], [], [], [], [], [], [], [], [], [], [], [], [], [], [], []],
            "parentIndex": [-1, 0, 0, 2, 0, 0, 5, 0, -1, 8, -1, 10, -1, 12, 12, 14],
            "nodeValue": [0, 4, 0, 5, 6, 0, 7, 8, 0, 9, 0, 10, 0, 12, 0, 14],
            "inputValue": {"index": [], "value": []},
            "textValue": {"index": [], "value": []},
            "optionSelected": {"index": []}
        },
        "layout": {
            "nodeIndex": [1, 3, 4, 6, 7, 9, 11, 13, 15],
            "bounds": [
                [40, 100, 80, 20],
                [125, 100, 60, 20],
                [190, 100, 15, 20],
                [210, 100, 40, 20],
                [252, 100, 10, 20],
                [40, 180, 90, 20],
                [40, 240, 80, 20],
                [40, 20, 80, 20],
                [40, 50, 100, 28]
            ]
        }
    });
    let parsed = parse_snapshot(
        &json!({"documents": [doc], "strings": strings}),
        &geom(true),
    );
    let texts: Vec<(&str, &str)> = parsed
        .text
        .iter()
        .map(|t| (t.role.as_str(), t.text.as_str()))
        .collect();
    assert_eq!(
        texts,
        vec![
            ("p", "Reporte del Senamhi y 31 °C ."),
            ("p", "Mínimo!"),
            ("h1", "Titular"),
        ]
    );
}

#[test]
fn filters_left_off_canvas_drawer_elements_and_text() {
    let strings = json!(["", "A", "href", "/cts", "CTS", "P", "DrawerText", "Visible"]);
    let doc = json!({
        "nodes": {
            "nodeType": [1, 3, 1, 3, 1, 3],
            "nodeName": [1, 0, 5, 0, 5, 0],
            "attributes": [[2, 3], [], [], [], [], []],
            "parentIndex": [-1, 0, -1, 2, -1, 4],
            "nodeValue": [0, 4, 0, 6, 0, 7],
            "inputValue": {"index": [], "value": []},
            "textValue": {"index": [], "value": []},
            "optionSelected": {"index": []}
        },
        "layout": {
            "nodeIndex": [0, 1, 2, 3, 4, 5],
            "bounds": [
                [-350, 300, 320, 40],
                [-340, 310, 100, 20],
                [-340, 500, 200, 20],
                [-340, 500, 200, 20],
                [40, 500, 200, 20],
                [40, 500, 200, 20]
            ]
        }
    });
    let parsed = parse_snapshot(
        &json!({"documents": [doc], "strings": strings}),
        &geom(true),
    );
    assert!(parsed.elements.is_empty(), "got: {:?}", parsed.elements);
    let txt: Vec<&str> = parsed.text.iter().map(|t| t.text.as_str()).collect();
    assert_eq!(txt, vec!["Visible"]);
}
