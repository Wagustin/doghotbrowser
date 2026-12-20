use super::dom::DomIndex;
use super::roles::{attr, has_attr, string};
use serde_json::Value;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct StyleInfo {
    pub fixed_or_sticky: bool,
    pub hidden: bool,
    pub pointer_none: bool,
    pub overflow_clip: bool,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Clipper {
    pub node: usize,
    pub rect: BoxRect,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct BoxRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Occluder {
    pub node: usize,
    pub rect: BoxRect,
    pub paint: i64,
}

/// Parses computedStyles matching ["position", "visibility", "opacity", "pointer-events", "overflow"].
pub(super) fn style_info(styles: &[Value], strings: &[Value], layout_i: usize) -> StyleInfo {
    let Some(row) = styles.get(layout_i).and_then(Value::as_array) else {
        return StyleInfo::default();
    };
    if row.len() < 4 {
        return StyleInfo::default();
    }
    let pos = string(strings, &row[0]);
    let vis = string(strings, &row[1]);
    let opa = string(strings, &row[2]);
    let ptr = string(strings, &row[3]);
    let ovf = row.get(4).map_or("", |v| string(strings, v));
    let ovf_low = ovf.trim().to_ascii_lowercase();
    let overflow_clip = matches!(
        ovf_low.as_str(),
        "hidden" | "clip" | "hidden hidden" | "clip clip"
    );
    let hidden = vis.eq_ignore_ascii_case("hidden")
        || vis.eq_ignore_ascii_case("collapse")
        || opa.parse::<f64>().is_ok_and(|o| o <= 0.01);
    StyleInfo {
        fixed_or_sticky: pos.eq_ignore_ascii_case("fixed") || pos.eq_ignore_ascii_case("sticky"),
        hidden,
        pointer_none: ptr.eq_ignore_ascii_case("none"),
        overflow_clip,
    }
}

pub(super) fn is_dialog_node(tag: &str, attrs: &Value, strings: &[Value]) -> bool {
    let explicit = attr(attrs, strings, "role");
    explicit.eq_ignore_ascii_case("dialog")
        || explicit.eq_ignore_ascii_case("alertdialog")
        || attr(attrs, strings, "aria-modal").eq_ignore_ascii_case("true")
        || (tag.eq_ignore_ascii_case("dialog") && has_attr(attrs, strings, "open"))
}

pub(super) fn is_giant_wrapper(tag: &str, w: f64, h: f64, vw: f64, vh: f64) -> bool {
    w * h > vw * vh * 0.55
        && matches!(
            tag.to_ascii_lowercase().as_str(),
            "html"
                | "body"
                | "main"
                | "div"
                | "section"
                | "article"
                | "header"
                | "footer"
                | "nav"
                | "aside"
        )
}

pub(super) fn maybe_occluder(
    node: usize,
    tag: &str,
    style: StyleInfo,
    is_dialog: bool,
    rect: BoxRect,
    viewport_area: f64,
    paint: i64,
) -> Option<Occluder> {
    if style.hidden || style.pointer_none || rect.w <= 0.0 || rect.h <= 0.0 {
        return None;
    }
    let root_bg = tag.eq_ignore_ascii_case("html") || tag.eq_ignore_ascii_case("body");
    if is_dialog || (style.fixed_or_sticky && !root_bg && rect.w * rect.h <= viewport_area * 0.98) {
        return Some(Occluder { node, rect, paint });
    }
    None
}

pub(super) fn is_hidden_or_clipped(
    dom: &DomIndex<'_>,
    node: usize,
    rect: BoxRect,
    fixed_or_sticky: bool,
    hidden_ancestors: &HashSet<usize>,
    clippers: &[Clipper],
) -> bool {
    let mut cur = node;
    while let Some(&p) = dom.parents.get(cur) {
        if p < 0 || p as usize == cur {
            break;
        }
        let pu = p as usize;
        if hidden_ancestors.contains(&pu) {
            return true;
        }
        cur = pu;
    }
    if fixed_or_sticky || clippers.is_empty() {
        return false;
    }
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;
    clippers.iter().any(|c| {
        let outside = cx < c.rect.x - 2.0
            || cx > c.rect.x + c.rect.w + 2.0
            || cy < c.rect.y - 2.0
            || cy > c.rect.y + c.rect.h + 2.0;
        outside && dom.is_ancestor(c.node, node)
    })
}

pub(super) fn is_occluded(
    dom: &DomIndex<'_>,
    node: usize,
    rect: BoxRect,
    paint: i64,
    occluders: &[Occluder],
) -> bool {
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;
    occluders.iter().any(|occ| {
        occ.paint > paint
            && cx >= occ.rect.x
            && cx <= occ.rect.x + occ.rect.w
            && cy >= occ.rect.y
            && cy <= occ.rect.y + occ.rect.h
            && !dom.is_ancestor(occ.node, node)
            && !dom.is_ancestor(node, occ.node)
    })
}

#[cfg(test)]
#[path = "visibility_tests.rs"]
mod visibility_tests;
