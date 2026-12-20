use super::*;
use crate::idmap::IdMap;
use serde_json::json;

fn geom(scroll_y: f64) -> Geometry {
    Geometry {
        width: 1280.0,
        height: 800.0,
        scroll_x: 0.0,
        scroll_y,
        zoom: 1.0,
        off_x: 0,
        off_y: 0,
        full_page: false,
    }
}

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
            "nodeType": [1], "nodeName": [1], "attributes": [[2, 3, 4, 5]], "parentIndex": [-1],
            "inputValue": {"index": [0], "value": [6]},
            "textValue": {"index": [], "value": []}, "optionSelected": {"index": []}
        },
        "layout": {"nodeIndex": [0], "bounds": [[10, 20, 120, 24]]}
    });
    let (els, _) = parse(&json!({"documents": [doc], "strings": strings}), &geom(0.0));
    assert_eq!(els.len(), 1);
    assert_eq!(els[0].value.as_deref(), Some("••••••"));
}

#[test]
fn skips_giant_clickable_wrapper_and_collapses_whitespace() {
    let strings = vec![
        json!(""),
        json!("DIV"),
        json!("BUTTON"),
        json!("Ir\n\n\tal\tcontenido"),
    ];
    let doc = json!({
        "nodes": {
            "nodeType": [1, 1, 3], "nodeName": [1, 2, 0], "attributes": [[], []],
            "isClickable": {"index": [0]}, "parentIndex": [-1, 0, 1], "nodeValue": [0, 0, 3],
            "inputValue": {"index": [], "value": []},
            "textValue": {"index": [], "value": []}, "optionSelected": {"index": []}
        },
        "layout": {"nodeIndex": [0, 1], "bounds": [[0, 0, 1280, 750], [20, 30, 120, 36]]}
    });
    let (els, _) = parse(&json!({"documents": [doc], "strings": strings}), &geom(0.0));
    assert_eq!(els.len(), 1);
    assert_eq!(els[0].role, "button");
    assert_eq!(els[0].name, "Ir al contenido");
}

#[test]
fn skips_presentation_role_and_joins_sibling_spans_with_spaces() {
    let strings = vec![
        json!(""),
        json!("DIV"),
        json!("role"),
        json!("presentation"),
        json!("option"),
        json!("SPAN"),
        json!("Acme Industries"),
        json!("ACME.LM"),
    ];
    let doc = json!({
        "nodes": {
            "nodeType": [1, 1, 1, 3, 1, 3], "nodeName": [1, 1, 5, 0, 5, 0],
            "attributes": [[2, 3], [2, 4], [], [], [], []],
            "parentIndex": [-1, 0, 1, 2, 1, 4], "nodeValue": [0, 0, 0, 6, 0, 7],
            "inputValue": {"index": [], "value": []},
            "textValue": {"index": [], "value": []}, "optionSelected": {"index": []}
        },
        "layout": {"nodeIndex": [0, 1], "bounds": [[80, 580, 500, 60], [80, 580, 500, 60]]}
    });
    let (els, _) = parse(&json!({"documents": [doc], "strings": strings}), &geom(0.0));
    assert_eq!(els.len(), 1);
    assert_eq!(els[0].role, "option");
    assert_eq!(els[0].name, "Acme Industries ACME.LM");
}

#[test]
fn detects_dialog_and_filters_occluded_background_and_sticky_header() {
    let strings = vec![
        json!(""),
        json!("DIV"),
        json!("BUTTON"),
        json!("role"),
        json!("dialog"),
        json!("aria-label"),
        json!("Aviso"),
        json!("Entendido"),
        json!("Atras"),
        json!("HEADER"),
        json!("A"),
        json!("href"),
        json!("/"),
        json!("sticky"),
        json!("visible"),
        json!("1"),
        json!("auto"),
        json!("static"),
        json!("Mercado"),
    ];
    let doc = json!({
        "nodes": {
            "nodeType": [1, 1, 1, 3, 1, 3, 1, 1, 3],
            "nodeName": [2, 1, 2, 0, 9, 0, 10, 0, 0],
            "attributes": [[5, 8], [3, 4, 5, 6], [5, 7], [], [], [], [11, 12], [], []],
            "parentIndex": [-1, -1, 1, 2, -1, 4, 4, 0, 6],
            "nodeValue": [0, 0, 0, 7, 0, 18, 0, 0, 18],
            "inputValue": {"index": [], "value": []},
            "textValue": {"index": [], "value": []}, "optionSelected": {"index": []}
        },
        "layout": {
            "nodeIndex": [0, 1, 2, 4, 6],
            "bounds": [
                [200, 100, 120, 40], [0, 80, 1280, 600], [400, 400, 120, 40],
                [0, 0, 1280, 60], [20, 10, 80, 30]
            ],
            "paintOrders": [1, 10, 11, 20, 21],
            "styles": [
                [17, 14, 15, 16], [17, 14, 15, 16], [17, 14, 15, 16],
                [13, 14, 15, 16], [17, 14, 15, 16]
            ]
        }
    });
    let parsed = parse_snapshot(&json!({"documents": [doc], "strings": strings}), &geom(0.0));
    assert_eq!(parsed.dialog.as_deref(), Some("Aviso"));
    let names: Vec<&str> = parsed
        .elements
        .iter()
        .map(|(_, e)| e.name.as_str())
        .collect();
    assert!(!names.contains(&"Atras"));
    assert!(names.contains(&"Entendido"));
    assert!(names.contains(&"Mercado"));
}

#[test]
fn idmap_preserves_ids_across_scroll_and_resets_on_new_url() {
    let mut ids = IdMap::default();
    let el = |name: &str| Element {
        id: 0,
        role: "link".into(),
        name: name.into(),
        rect: Rect::default(),
        states: Vec::new(),
        value: None,
    };
    let mut first = vec![(Some(101), el("Header")), (Some(202), el("Item"))];
    ids.assign("https://quotes.example/mercado", &mut first);
    assert_eq!((first[0].1.id, first[1].1.id), (1, 2));
    let mut scrolled = vec![(Some(303), el("NewRow")), (Some(101), el("Header"))];
    ids.assign("https://quotes.example/mercado", &mut scrolled);
    assert_eq!((scrolled[0].1.id, scrolled[1].1.id), (3, 1));
    let mut nav = vec![(Some(500), el("Other"))];
    ids.assign("https://quotes.example/explorer", &mut nav);
    assert_eq!(nav[0].1.id, 1);
}

#[test]
fn skips_sr_only_tiny_elements_and_text_blocks() {
    let strings = vec![json!(""), json!("LABEL"), json!("P"), json!("Oculto")];
    let doc = json!({
        "nodes": {
            "nodeType": [1, 1, 3, 3], "nodeName": [1, 2, 0, 0],
            "attributes": [[], []], "isClickable": {"index": [0]},
            "parentIndex": [-1, -1, 0, 1], "nodeValue": [0, 0, 3, 3],
            "inputValue": {"index": [], "value": []},
            "textValue": {"index": [], "value": []}, "optionSelected": {"index": []}
        },
        "layout": {
            "nodeIndex": [0, 1, 2, 3],
            "bounds": [[10, 10, 1, 1], [10, 20, 100, 1], [10, 10, 1, 1], [10, 20, 1, 1]]
        }
    });
    let (els, txt) = parse(&json!({"documents": [doc], "strings": strings}), &geom(0.0));
    assert!(els.is_empty());
    assert!(txt.is_empty());
}
