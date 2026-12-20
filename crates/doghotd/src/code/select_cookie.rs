use super::{is_container, role_priority};
use doghot_proto::{Element, View};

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
        "aceptar todo",
        "aceptar",
        "accept all",
        "accept",
        "agree",
        "entendido",
        "allow all",
        "permitir",
        "ok",
    ];
    let mut best: Option<((u8, u8, usize), &Element)> = None;
    for (idx, el) in view.elements.iter().enumerate() {
        if is_container(&el.role) {
            continue;
        }
        let n = el.name.trim().to_lowercase();
        let label_score = LABELS.iter().find_map(|lbl| match () {
            _ if n == *lbl => Some(0u8),
            _ if *lbl == "ok" => None,
            _ if n.starts_with(lbl) => Some(1u8),
            _ if n.contains(lbl) => Some(2u8),
            _ => None,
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
