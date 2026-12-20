use super::*;
use doghot_proto::{Rect, RestState};

fn el(id: u32, role: &str, name: &str) -> Element {
    Element {
        id,
        role: role.into(),
        name: name.into(),
        rect: Rect {
            x: 0,
            y: 0,
            width: 10,
            height: 10,
        },
        states: vec![],
        value: None,
        href: None,
    }
}

fn view(els: Vec<Element>, dialog: Option<&str>) -> View {
    View {
        id: 1,
        timestamp: "".into(),
        url: "https://ex.com".into(),
        title: "Ex".into(),
        screen_width: 1280,
        screen_height: 720,
        state: RestState::Active,
        focus: None,
        scroll_x: 0,
        scroll_y: 0,
        scroll_height: 720,
        tabs: vec![],
        elements: els,
        text: vec![],
        dialog: dialog.map(str::to_owned),
        pending: None,
    }
}

#[test]
fn button_beats_region_and_exact_beats_contains() {
    let v = view(
        vec![
            el(1, "region", "Aceptar"),
            el(2, "button", "Aceptar todo"),
            el(3, "button", "Aceptar"),
        ],
        None,
    );
    let loc = Locator {
        name: Some("aceptar".into()),
        ..Default::default()
    };
    let ids: Vec<u32> = match_all(&v, &loc).iter().map(|e| e.id).collect();
    assert_eq!(ids, vec![3, 1, 2]);
}

#[test]
fn cookie_accept_skips_containers_and_prefers_button() {
    let v = view(
        vec![
            el(1, "dialog", "Cookies"),
            el(2, "region", "Aceptar todo"),
            el(3, "link", "Aceptar"),
            el(4, "button", "Aceptar todo"),
        ],
        Some("Uso de cookies"),
    );
    assert_eq!(find_cookie_accept(&v).map(|e| e.id), Some(4));
    assert!(find_cookie_accept(&view(vec![el(1, "button", "Aceptar")], None)).is_none());
}

#[test]
fn error_with_context_json_shape() {
    let v = view(
        (1..=12)
            .map(|i| el(i, "button", &format!("B{i}")))
            .collect(),
        Some("dlg"),
    );
    let p: Value = serde_json::from_str(&error_with_context(&v, "boom")).unwrap();
    assert_eq!(p["error"], "boom");
    assert_eq!(p["url"], "https://ex.com");
    assert_eq!(p["dialog"], "dlg");
    assert_eq!(p["candidates"].as_array().unwrap().len(), 10);
    assert!(p["candidates"][0].get("id").is_some());
}

#[test]
fn resolve_strict_disambiguates_multiple_matches() {
    let v = view(
        vec![el(1, "textbox", "Email"), el(2, "combobox", "City")],
        None,
    );
    let amb = Locator::from_value(&json!({"role": "textbox"})).unwrap();
    assert!(resolve_strict(&v, &amb)
        .unwrap_err()
        .contains("ambiguous locator"));
    let by_nth = Locator::from_value(&json!({"role": "textbox", "nth": 0})).unwrap();
    assert_eq!(resolve_strict(&v, &by_nth).unwrap().id, 1);
    let by_name = Locator::from_value(&json!({"role": "textbox", "name": "City"})).unwrap();
    assert_eq!(resolve_strict(&v, &by_name).unwrap().id, 2);
}

#[test]
fn popup_dismiss_without_cookie_ctx_skips_long_links() {
    let v_no = view(
        vec![
            el(1, "link", "No gracias, lee la noticia completa..."),
            el(2, "region", "NO GRACIAS"),
        ],
        None,
    );
    assert!(find_cookie_accept(&v_no).is_none());
    let v_yes = view(
        vec![
            el(1, "link", "No gracias, lee la noticia completa..."),
            el(2, "region", "NO GRACIAS"),
            el(3, "button", "NO GRACIAS"),
        ],
        None,
    );
    assert_eq!(find_cookie_accept(&v_yes).map(|e| e.id), Some(3));
}

#[test]
fn dismiss_labels_and_modal_close_guard() {
    for lbl in [
        "Quizás luego",
        "Omitir",
        "Maybe later",
        "Rechazar todo",
        "Seguir leyendo",
    ] {
        let v = view(vec![el(1, "button", lbl)], None);
        assert_eq!(find_cookie_accept(&v).map(|e| e.id), Some(1), "label={lbl}");
    }
    let normal = view(vec![el(1, "button", "×"), el(2, "button", "x")], None);
    assert!(find_cookie_accept(&normal).is_none());
    let modal = view(
        vec![el(1, "link", "×"), el(2, "button", "×")],
        Some("Newsletter"),
    );
    assert_eq!(find_cookie_accept(&modal).map(|e| e.id), Some(2));
    let mut vig = view(vec![el(3, "clickable", "x")], None);
    vig.url = "https://news.example/#google_vignette".into();
    assert_eq!(find_cookie_accept(&vig).map(|e| e.id), Some(3));
}
