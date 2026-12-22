//! Semantic element locator, cookie-accept heuristic, and rich selector errors.
use doghot_proto::{Element, View};
use serde_json::{json, Value};

#[derive(Clone, Debug, Default)]
pub struct Locator {
    pub role: Option<String>,
    pub name: Option<String>,
    pub text: Option<String>,
    pub nth: usize,
    pub nth_set: bool,
}

impl Locator {
    pub fn from_value(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        let opt = |k: &str| {
            obj.get(k)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        let (role, name, text) = (opt("role"), opt("name"), opt("text"));
        if role.is_none() && name.is_none() && text.is_none() {
            return None;
        }
        let nth = obj.get("nth").and_then(Value::as_u64).unwrap_or(0) as usize;
        let nth_set = obj.get("nth").is_some();
        Some(Self {
            role,
            name,
            text,
            nth,
            nth_set,
        })
    }
}

fn role_matches(el_role: &str, want: &str) -> bool {
    el_role.eq_ignore_ascii_case(want)
        || (want.eq_ignore_ascii_case("textbox")
            && matches!(
                el_role.to_ascii_lowercase().as_str(),
                "searchbox" | "combobox" | "input"
            ))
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
    matches!(
        role.to_ascii_lowercase().as_str(),
        "region" | "dialog" | "generic" | "document" | "main"
    )
}

pub fn match_all<'a>(view: &'a View, loc: &Locator) -> Vec<&'a Element> {
    let query = loc
        .name
        .as_deref()
        .or(loc.text.as_deref())
        .map(str::to_lowercase);
    let mut hits: Vec<((u8, u8, usize), &'a Element)> = Vec::new();
    for (idx, el) in view.elements.iter().enumerate() {
        if loc
            .role
            .as_deref()
            .is_some_and(|r| !role_matches(&el.role, r))
        {
            continue;
        }
        let score = match query.as_deref() {
            Some(q) => {
                let n = el.name.to_lowercase();
                if n == q {
                    0
                } else if n.starts_with(q) {
                    1
                } else if n.contains(q) {
                    2
                } else {
                    continue;
                }
            }
            None => 0,
        };
        let prio = if loc.role.is_some() {
            0
        } else {
            role_priority(&el.role)
        };
        hits.push(((score, prio, idx), el));
    }
    hits.sort_by_key(|(k, _)| *k);
    hits.into_iter().map(|(_, el)| el).collect()
}

pub fn resolve_one<'a>(view: &'a View, loc: &Locator) -> Result<&'a Element, String> {
    let matches = match_all(view, loc);
    matches.get(loc.nth).copied().ok_or_else(|| {
        error_with_context(
            view,
            &format!(
                "no element matches {} (matches={})",
                describe(loc),
                matches.len()
            ),
        )
    })
}

/// The locator as the agent wrote it, not as Rust prints it.
fn describe(loc: &Locator) -> String {
    let parts: Vec<String> = [
        ("role", &loc.role),
        ("name", &loc.name),
        ("text", &loc.text),
    ]
    .iter()
    .filter_map(|(key, value)| value.as_ref().map(|v| format!("{key} {v:?}")))
    .collect();
    parts.join(", ")
}

pub fn resolve_strict<'a>(view: &'a View, loc: &Locator) -> Result<&'a Element, String> {
    let matches = match_all(view, loc);
    if loc.name.is_none() && loc.text.is_none() && !loc.nth_set && matches.len() > 1 {
        let list: Vec<Value> = matches
            .iter()
            .take(10)
            .map(|e| json!({"id": e.id, "role": e.role, "name": e.name}))
            .collect();
        let msg = format!(
            "ambiguous locator ({} matches): pass name/text or nth",
            matches.len()
        );
        let out = json!({"error": msg, "url": view.url, "dialog": view.dialog, "matches": list});
        return Err(out.to_string());
    }
    matches.get(loc.nth).copied().ok_or_else(|| {
        error_with_context(
            view,
            &format!(
                "no element matches {} (matches={})",
                describe(loc),
                matches.len()
            ),
        )
    })
}

#[path = "select_cookie.rs"]
mod cookie;
pub use cookie::find_cookie_accept;

pub fn error_with_context(view: &View, msg: &str) -> String {
    let candidates: Vec<Value> = view
        .elements
        .iter()
        .filter(|e| !is_container(&e.role))
        .take(10)
        .map(|e| json!({"id": e.id, "role": e.role, "name": e.name}))
        .collect();
    json!({"error": msg, "url": view.url, "dialog": view.dialog, "candidates": candidates})
        .to_string()
}

#[cfg(test)]
#[path = "select_tests.rs"]
mod tests;
