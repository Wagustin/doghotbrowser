//! Semantic element locator, cookie-accept heuristic, and rich selector errors.
use doghot_proto::{Element, View};
use serde_json::{json, Value};

#[derive(Clone, Debug, Default)]
pub struct Locator {
    pub role: Option<String>,
    pub name: Option<String>,
    pub text: Option<String>,
    pub nth: usize,
}

impl Locator {
    pub fn from_value(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        let opt = |k: &str| {
            obj.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
        };
        let (role, name, text) = (opt("role"), opt("name"), opt("text"));
        if role.is_none() && name.is_none() && text.is_none() {
            return None;
        }
        let nth = obj.get("nth").and_then(Value::as_u64).unwrap_or(0) as usize;
        Some(Self { role, name, text, nth })
    }
}

fn role_matches(el_role: &str, want: &str) -> bool {
    el_role.eq_ignore_ascii_case(want)
        || (want.eq_ignore_ascii_case("textbox")
            && matches!(el_role.to_ascii_lowercase().as_str(), "searchbox" | "combobox" | "input"))
}

fn role_priority(role: &str) -> u8 {
    match role.to_ascii_lowercase().as_str() {
        "button" => 0,
        "link" => 1,
        "menuitem" | "option" | "tab" => 2,
        "textbox" | "searchbox" | "combobox" | "input" => 3,
        "checkbox" | "radio" => 4,
        "clickable" => 5,
        "region" | "dialog" | "generic" | "document" | "main" => 9,
        _ => 6,
    }
}

fn is_container(role: &str) -> bool {
    matches!(role.to_ascii_lowercase().as_str(), "region" | "dialog" | "generic" | "document" | "main")
}

pub fn match_all<'a>(view: &'a View, loc: &Locator) -> Vec<&'a Element> {
    let query = loc.name.as_deref().or(loc.text.as_deref()).map(str::to_lowercase);
    let mut hits: Vec<((u8, u8, usize), &'a Element)> = Vec::new();
    for (idx, el) in view.elements.iter().enumerate() {
        if loc.role.as_deref().is_some_and(|r| !role_matches(&el.role, r)) {
            continue;
        }
        let score = match query.as_deref() {
            Some(q) => {
                let n = el.name.to_lowercase();
                if n == q { 0 } else if n.starts_with(q) { 1 } else if n.contains(q) { 2 } else { continue; }
            }
            None => 0,
        };
        let prio = if loc.role.is_some() { 0 } else { role_priority(&el.role) };
        hits.push(((score, prio, idx), el));
    }
    hits.sort_by_key(|(k, _)| *k);
    hits.into_iter().map(|(_, el)| el).collect()
}

pub fn resolve_one<'a>(view: &'a View, loc: &Locator) -> Result<&'a Element, String> {
    let matches = match_all(view, loc);
    matches
        .get(loc.nth)
        .copied()
        .ok_or_else(|| error_with_context(view, &format!("locator not found (matches={}): {loc:?}", matches.len())))
}

pub fn find_cookie_accept(view: &View) -> Option<&Element> {
    let has_ctx = |s: &str| {
        let l = s.to_lowercase();
        l.contains("cookie") || l.contains("privacidad") || l.contains("consent")
    };
    let in_cookie_ctx = view.dialog.as_deref().is_some_and(has_ctx)
        || view.elements.iter().any(|e| has_ctx(&e.name));
    if !in_cookie_ctx {
        return None;
    }
    const LABELS: &[&str] = &[
        "aceptar todo", "aceptar", "accept all", "accept",
        "agree", "entendido", "allow all", "permitir", "ok",
    ];
    let mut best: Option<((u8, u8, usize), &Element)> = None;
    for (idx, el) in view.elements.iter().enumerate() {
        if is_container(&el.role) {
            continue;
        }
        let n = el.name.trim().to_lowercase();
        let label_score = LABELS.iter().find_map(|lbl| {
            if n == *lbl {
                Some(0u8)
            } else if *lbl == "ok" {
                None
            } else if n.starts_with(lbl) {
                Some(1u8)
            } else if n.contains(lbl) {
                Some(2u8)
            } else {
                None
            }
        });
        if let Some(lscore) = label_score {
            let key = (role_priority(&el.role), lscore, idx);
            if best.is_none_or(|(bk, _)| key < bk) {
                best = Some((key, el));
            }
        }
    }
    best.map(|(_, el)| el)
}

pub fn error_with_context(view: &View, msg: &str) -> String {
    let candidates: Vec<Value> = view
        .elements
        .iter()
        .filter(|e| !is_container(&e.role))
        .take(10)
        .map(|e| json!({"id": e.id, "role": e.role, "name": e.name}))
        .collect();
    json!({"error": msg, "url": view.url, "dialog": view.dialog, "candidates": candidates}).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use doghot_proto::{Rect, RestState};

    fn el(id: u32, role: &str, name: &str) -> Element {
        Element { id, role: role.into(), name: name.into(), rect: Rect { x: 0, y: 0, width: 10, height: 10 }, states: vec![], value: None }
    }

    fn view(els: Vec<Element>, dialog: Option<&str>) -> View {
        View {
            id: 1, timestamp: "".into(), url: "https://ex.com".into(), title: "Ex".into(),
            screen_width: 1280, screen_height: 720, state: RestState::Active, focus: None,
            scroll_x: 0, scroll_y: 0, scroll_height: 720, tabs: vec![], elements: els,
            text: vec![], dialog: dialog.map(str::to_owned), pending: None,
        }
    }

    #[test]
    fn button_beats_region_and_exact_beats_contains() {
        let v = view(vec![el(1, "region", "Aceptar"), el(2, "button", "Aceptar todo"), el(3, "button", "Aceptar")], None);
        let loc = Locator { name: Some("aceptar".into()), ..Default::default() };
        let ids: Vec<u32> = match_all(&v, &loc).iter().map(|e| e.id).collect();
        assert_eq!(ids, vec![3, 1, 2]);
    }

    #[test]
    fn cookie_accept_skips_containers_and_prefers_button() {
        let v = view(vec![el(1, "dialog", "Cookies"), el(2, "region", "Aceptar todo"), el(3, "link", "Aceptar"), el(4, "button", "Aceptar todo")], Some("Uso de cookies"));
        assert_eq!(find_cookie_accept(&v).map(|e| e.id), Some(4));
        assert!(find_cookie_accept(&view(vec![el(1, "button", "Aceptar")], None)).is_none());
    }

    #[test]
    fn error_with_context_json_shape() {
        let v = view((1..=12).map(|i| el(i, "button", &format!("B{i}"))).collect(), Some("dlg"));
        let p: Value = serde_json::from_str(&error_with_context(&v, "boom")).unwrap();
        assert_eq!(p["error"], "boom");
        assert_eq!(p["url"], "https://ex.com");
        assert_eq!(p["dialog"], "dlg");
        assert_eq!(p["candidates"].as_array().unwrap().len(), 10);
        assert!(p["candidates"][0].get("id").is_some());
    }
}
