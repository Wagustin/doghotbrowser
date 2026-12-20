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
fn filters_links_inside_opacity_zero_collapsed_clip_and_aria_hidden() {
    let strings = json!([
        "",
        "DIV",
        "A",
        "href",
        "/hidden-op",
        "/hidden-clip",
        "/hidden-aria",
        "/visible",
        "OpZero",
        "Clipped",
        "AriaHid",
        "Visible",
        "aria-hidden",
        "true",
        "static",
        "visible",
        "0",
        "1",
        "auto",
        "hidden",
        "none"
    ]);
    let doc = json!({
        "nodes": {
            "nodeType": [1, 1, 3, 1, 1, 3, 1, 1, 3, 1, 3],
            "nodeName": [1, 2, 0, 1, 2, 0, 1, 2, 0, 2, 0],
            "attributes": [
                [], [3, 4], [],
                [], [3, 5], [],
                [12, 13], [3, 6], [],
                [3, 7], []
            ],
            "parentIndex": [-1, 0, 1, -1, 3, 4, -1, 6, 7, -1, 9],
            "nodeValue": [0, 0, 8, 0, 0, 9, 0, 0, 10, 0, 11],
            "inputValue": {"index": [], "value": []},
            "textValue": {"index": [], "value": []},
            "optionSelected": {"index": []}
        },
        "layout": {
            "nodeIndex": [0, 1, 3, 4, 6, 7, 9],
            "bounds": [
                [0, 0, 200, 100], [10, 10, 80, 20],
                [0, 120, 200, 0], [10, 120, 80, 20],
                [0, 200, 200, 100], [10, 210, 80, 20],
                [10, 300, 80, 20]
            ],
            "styles": [
                [14, 15, 16, 18, 15],
                [14, 15, 17, 18, 15],
                [14, 15, 17, 18, 19],
                [14, 15, 17, 18, 15],
                [14, 15, 17, 18, 15],
                [14, 15, 17, 18, 15],
                [14, 15, 17, 18, 15]
            ]
        }
    });
    let parsed = parse_snapshot(
        &json!({"documents": [doc], "strings": strings}),
        &geom(true),
    );
    let names: Vec<&str> = parsed
        .elements
        .iter()
        .map(|(_, e)| e.name.as_str())
        .collect();
    assert_eq!(names, vec!["Visible"]);
}

#[test]
fn filters_negative_y_offscreen_and_detects_aria_modal() {
    let strings = json!([
        "",
        "DIV",
        "A",
        "href",
        "/top-off",
        "/ok",
        "Offscreen",
        "Ok",
        "aria-modal",
        "true",
        "aria-label",
        "Suscribete"
    ]);
    let doc = json!({
        "nodes": {
            "nodeType": [1, 3, 1, 3, 1],
            "nodeName": [2, 0, 2, 0, 1],
            "attributes": [[3, 4], [], [3, 5], [], [8, 9, 10, 11]],
            "parentIndex": [-1, 0, -1, 2, -1],
            "nodeValue": [0, 6, 0, 7, 0],
            "inputValue": {"index": [], "value": []},
            "textValue": {"index": [], "value": []},
            "optionSelected": {"index": []}
        },
        "layout": {
            "nodeIndex": [0, 2, 4],
            "bounds": [[10, -9999, 100, 20], [10, 50, 100, 20], [100, 100, 400, 300]]
        }
    });
    let parsed = parse_snapshot(
        &json!({"documents": [doc], "strings": strings}),
        &geom(true),
    );
    assert_eq!(parsed.dialog.as_deref(), Some("Suscribete"));
    let links: Vec<&str> = parsed
        .elements
        .iter()
        .filter(|(_, e)| e.role == "link")
        .map(|(_, e)| e.name.as_str())
        .collect();
    assert_eq!(links, vec!["Ok"]);
}

#[test]
fn clips_child_outside_overflow_hidden_parent() {
    let strings = json!([
        "", "DIV", "A", "href", "/out", "/in", "Out", "In", "static", "visible", "1", "auto",
        "hidden"
    ]);
    let doc = json!({
        "nodes": {
            "nodeType": [1, 1, 3, 1, 3],
            "nodeName": [1, 2, 0, 2, 0],
            "attributes": [[], [3, 4], [], [3, 5], []],
            "parentIndex": [-1, 0, 1, 0, 3],
            "nodeValue": [0, 0, 6, 0, 7],
            "inputValue": {"index": [], "value": []},
            "textValue": {"index": [], "value": []},
            "optionSelected": {"index": []}
        },
        "layout": {
            "nodeIndex": [0, 1, 3],
            "bounds": [[0, 0, 200, 100], [10, 200, 80, 20], [10, 20, 80, 20]],
            "styles": [
                [8, 9, 10, 11, 12],
                [8, 9, 10, 11, 9],
                [8, 9, 10, 11, 9]
            ]
        }
    });
    let parsed = parse_snapshot(
        &json!({"documents": [doc], "strings": strings}),
        &geom(true),
    );
    let names: Vec<&str> = parsed
        .elements
        .iter()
        .map(|(_, e)| e.name.as_str())
        .collect();
    assert_eq!(names, vec!["In"]);
}
