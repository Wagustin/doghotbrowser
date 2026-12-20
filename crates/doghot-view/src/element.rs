use super::dom::DomIndex;
use super::roles::attr;
use doghot_proto::{Element, Rect};
use serde_json::Value;

pub(super) struct Candidate {
    pub node: usize,
    pub vx: f64,
    pub vy: f64,
    pub w: f64,
    pub h: f64,
    pub paint: i64,
    pub key: Option<i64>,
    pub el: Element,
}

pub(super) fn element_name(
    dom: &DomIndex<'_>,
    strings: &[Value],
    i: usize,
    tag: &str,
    attrs: &Value,
) -> String {
    let mut name = attr(attrs, strings, "aria-label").to_owned();
    if name.is_empty() {
        name = attr(attrs, strings, "placeholder").to_owned();
    }
    if name.is_empty() {
        name = attr(attrs, strings, "title").to_owned();
    }
    if name.is_empty()
        && (tag.eq_ignore_ascii_case("input") || tag.eq_ignore_ascii_case("textarea"))
    {
        name = dom.label(strings, i, attrs);
    }
    if name.is_empty() {
        name = dom.descendants(strings, i);
    }
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(80)
        .collect()
}

pub(super) fn element_value(
    dom: &DomIndex<'_>,
    strings: &[Value],
    i: usize,
    tag: &str,
    attrs: &Value,
) -> Option<String> {
    let raw = dom
        .input_values
        .get(&i)
        .copied()
        .or_else(|| dom.text_values.get(&i).copied())
        .unwrap_or("");
    let text = if !raw.is_empty() {
        raw.to_owned()
    } else if tag.eq_ignore_ascii_case("select") {
        dom.selected_option_text(strings, i)
    } else {
        String::new()
    };
    if text.is_empty() {
        return None;
    }
    if tag.eq_ignore_ascii_case("input")
        && attr(attrs, strings, "type").eq_ignore_ascii_case("password")
    {
        Some("••••••".to_owned())
    } else {
        Some(text)
    }
}

pub(super) fn dedupe_clickables(visible: &mut Vec<Candidate>) {
    let semantic: Vec<(Rect, String)> = visible
        .iter()
        .filter(|c| c.el.role != "clickable")
        .map(|c| (c.el.rect.clone(), c.el.name.clone()))
        .collect();
    visible.retain(|c| {
        c.el.role != "clickable"
            || !semantic.iter().any(|(r, n)| {
                n == &c.el.name
                    && (r.x - c.el.rect.x).abs() <= 2
                    && (r.y - c.el.rect.y).abs() <= 2
                    && r.width.abs_diff(c.el.rect.width) <= 2
                    && r.height.abs_diff(c.el.rect.height) <= 2
            })
    });
}
