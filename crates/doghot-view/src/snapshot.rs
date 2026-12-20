use super::dom::{slice, DomIndex};
use super::element::{dedupe_clickables, element_href, element_name, element_value, Candidate};
use super::occlude::{
    is_dialog_node, is_giant_wrapper, is_hidden_or_clipped, is_occluded, maybe_occluder,
    style_info, BoxRect, Clipper,
};
use super::roles::{attr, role, string};
use super::text::blocks;
use doghot_proto::{Element, Rect, TextBlock};
use serde_json::Value;
use std::collections::HashSet;

pub(super) struct Geometry {
    pub width: f64,
    pub height: f64,
    pub scroll_x: f64,
    pub scroll_y: f64,
    pub zoom: f64,
    pub off_x: i32,
    pub off_y: i32,
    pub full_page: bool,
}

#[derive(Default)]
pub(super) struct ParsedSnapshot {
    pub elements: Vec<(Option<i64>, Element)>,
    pub text: Vec<TextBlock>,
    pub dialog: Option<String>,
    pub doc_url: String,
    pub doc_title: String,
    pub content_height: u32,
}

pub(super) fn parse_snapshot(value: &Value, geometry: &Geometry) -> ParsedSnapshot {
    let mut out = ParsedSnapshot::default();
    let Some(doc) = value["documents"].as_array().and_then(|d| d.first()) else {
        return out;
    };
    let strings = slice(&value["strings"]);
    out.doc_url = string(strings, &doc["documentURL"]).to_owned();
    out.doc_title = string(strings, &doc["title"]).to_owned();
    out.content_height = doc["contentHeight"].as_f64().unwrap_or(0.0).max(0.0) as u32;
    let layout = &doc["layout"];
    let (Some(indices), Some(bounds)) =
        (layout["nodeIndex"].as_array(), layout["bounds"].as_array())
    else {
        return out;
    };
    let styles = slice(&layout["styles"]);
    let paint_orders = slice(&layout["paintOrders"]);
    let backend_ids = slice(&doc["nodes"]["backendNodeId"]);
    let dom = DomIndex::build(&doc["nodes"], strings);
    let mut occluders = Vec::new();
    let mut clippers = Vec::new();
    let mut hidden_ancestors = HashSet::new();
    let mut candidates = Vec::new();
    let mut dialog: Option<(i64, String)> = None;
    let area = geometry.width * geometry.height;
    for (layout_i, (idx, bounds_v)) in indices.iter().zip(bounds).enumerate() {
        let Some(i) = idx.as_u64().map(|n| n as usize) else {
            continue;
        };
        let Some(b) = bounds_v.as_array() else {
            continue;
        };
        if b.len() < 4 || dom.node_type(i) != Some(1) {
            continue;
        }
        let (x, y, w, h) = (
            b[0].as_f64().unwrap_or(0.0),
            b[1].as_f64().unwrap_or(0.0),
            b[2].as_f64().unwrap_or(0.0),
            b[3].as_f64().unwrap_or(0.0),
        );
        let (vx, vy) = (x - geometry.scroll_x, y - geometry.scroll_y);
        let style = style_info(styles, strings, layout_i);
        let tag = dom.node_name(i, strings);
        let attrs = dom.node_attrs(i);
        let is_dlg = is_dialog_node(tag, attrs, strings);
        let is_root_bg = tag.eq_ignore_ascii_case("html") || tag.eq_ignore_ascii_case("body");
        let aria_hidden = attr(attrs, strings, "aria-hidden").eq_ignore_ascii_case("true");
        let collapsed_clip = style.overflow_clip && !is_root_bg && (w <= 2.0 || h <= 2.0);
        if style.hidden || (aria_hidden && !is_dlg) || collapsed_clip {
            hidden_ancestors.insert(i);
            continue;
        }
        let rect = BoxRect { x: vx, y: vy, w, h };
        if style.overflow_clip && !is_root_bg && w > 2.0 && h > 2.0 {
            clippers.push(Clipper { node: i, rect });
        }
        if w <= 0.0 || h <= 0.0 || (w <= 2.0 && h <= 2.0) || y + h <= -10.0 {
            continue;
        }
        if vx + w <= -50.0 || vx >= geometry.width + 50.0 {
            continue;
        }
        if !geometry.full_page
            && (vx + w <= 0.0 || vy + h <= 0.0 || vx >= geometry.width || vy >= geometry.height)
        {
            continue;
        }
        let paint = paint_orders
            .get(layout_i)
            .and_then(Value::as_i64)
            .unwrap_or(layout_i as i64);
        if let Some(occ) = maybe_occluder(i, tag, style, is_dlg, rect, area, paint) {
            occluders.push(occ);
        }
        let Some(r) = role(tag, attrs, strings, dom.clickable.contains(&i)) else {
            continue;
        };
        if (style.pointer_none && !is_dlg && r != "heading")
            || (r == "clickable" && is_giant_wrapper(tag, w, h, geometry.width, geometry.height))
        {
            continue;
        }
        let name = element_name(&dom, strings, i, tag, attrs);
        if is_dlg && dialog.as_ref().is_none_or(|(best, _)| paint >= *best) {
            let label = if name.is_empty() {
                "dialog".to_owned()
            } else {
                name.chars().take(100).collect()
            };
            dialog = Some((paint, label));
        }
        let el = Element {
            id: 0,
            role: r,
            name,
            rect: Rect {
                x: (vx * geometry.zoom).round() as i32 + geometry.off_x,
                y: (vy * geometry.zoom).round() as i32 + geometry.off_y,
                width: (w * geometry.zoom).round() as u32,
                height: (h * geometry.zoom).round() as u32,
            },
            states: Vec::new(),
            value: element_value(&dom, strings, i, tag, attrs),
            href: element_href(&out.doc_url, tag, attrs, strings),
        };
        candidates.push(Candidate {
            node: i,
            vx,
            vy,
            w,
            h,
            paint,
            fixed_or_sticky: style.fixed_or_sticky,
            key: backend_ids.get(i).and_then(Value::as_i64),
            el,
        });
    }
    let mut visible: Vec<_> = candidates
        .into_iter()
        .filter(|c| {
            let rect = BoxRect {
                x: c.vx,
                y: c.vy,
                w: c.w,
                h: c.h,
            };
            !is_hidden_or_clipped(
                &dom,
                c.node,
                rect,
                c.fixed_or_sticky,
                &hidden_ancestors,
                &clippers,
            ) && !is_occluded(&dom, c.node, rect, c.paint, &occluders)
        })
        .collect();
    dedupe_clickables(&mut visible);
    visible.sort_by(|a, b| a.vy.total_cmp(&b.vy).then(a.vx.total_cmp(&b.vx)));
    out.elements = visible.into_iter().map(|c| (c.key, c.el)).collect();
    out.text = blocks(doc, strings, indices, bounds, geometry, &hidden_ancestors);
    out.dialog = dialog.map(|(_, title)| title);
    out
}

#[cfg(test)]
pub(super) fn parse(value: &Value, geometry: &Geometry) -> (Vec<Element>, Vec<TextBlock>) {
    let mut parsed = parse_snapshot(value, geometry);
    for (idx, (_, el)) in parsed.elements.iter_mut().enumerate() {
        el.id = idx as u32 + 1;
    }
    (
        parsed.elements.into_iter().map(|(_, el)| el).collect(),
        parsed.text,
    )
}

#[cfg(test)]
#[path = "snapshot_tests.rs"]
mod tests;
