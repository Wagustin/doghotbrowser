use super::dom::{is_non_content_tag, slice};
use super::roles::{attr, string};
use super::snapshot::Geometry;
#[path = "text_tables.rs"]
mod tables;
#[path = "text_tags.rs"]
mod tags;
use doghot_proto::TextBlock;
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use tables::{collapse_tables, GroupedText};
use tags::{clean_text, is_block_tag, is_inline_tag};

pub(super) fn blocks(
    doc: &Value,
    strings: &[Value],
    indices: &[Value],
    bounds: &[Value],
    geometry: &Geometry,
    hidden_ancestors: &HashSet<usize>,
) -> Vec<TextBlock> {
    let nodes = &doc["nodes"];
    let (parents, types) = (slice(&nodes["parentIndex"]), slice(&nodes["nodeType"]));
    let (values, names) = (slice(&nodes["nodeValue"]), slice(&nodes["nodeName"]));
    let attrs = slice(&nodes["attributes"]);
    let mut grouped: BTreeMap<usize, GroupedText> = BTreeMap::new();
    for (layout_i, node) in indices.iter().filter_map(Value::as_u64).enumerate() {
        let i = node as usize;
        if types.get(i).and_then(Value::as_u64) != Some(3) {
            continue;
        }
        let cleaned = clean_text(string(strings, values.get(i).unwrap_or(&Value::Null)).trim());
        if cleaned.is_empty() {
            continue;
        }
        let Some(b) = bounds.get(layout_i).and_then(Value::as_array) else {
            continue;
        };
        if b.len() < 4 {
            continue;
        }
        let (dx, dy) = (b[0].as_f64().unwrap_or(0.0), b[1].as_f64().unwrap_or(0.0));
        let (vx, vy) = (dx - geometry.scroll_x, dy - geometry.scroll_y);
        let (bw, bh) = (b[2].as_f64().unwrap_or(0.0), b[3].as_f64().unwrap_or(0.0));
        if bw <= 2.0 || bh <= 2.0 || dy + bh <= -10.0 {
            continue;
        }
        if geometry.width > 0.0 && (vx + bw <= 2.0 || vx >= geometry.width - 2.0) {
            continue;
        }
        if !geometry.full_page
            && geometry.height > 0.0
            && (vy + bh < -80.0 || vy > geometry.height + 160.0)
        {
            continue;
        }
        let Some((nearest, in_aside)) =
            resolve_owner(i, parents, types, names, attrs, strings, hidden_ancestors)
        else {
            continue;
        };
        let entry = grouped.entry(nearest).or_insert_with(|| GroupedText {
            content: String::new(),
            x: (vx * geometry.zoom).round() as i32 + geometry.off_x,
            y: (vy * geometry.zoom).round() as i32 + geometry.off_y,
            in_aside,
        });
        if !entry.content.is_empty() {
            entry.content.push(' ');
        }
        entry.content.push_str(&cleaned);
    }
    collapse_tables(grouped, parents, names, strings, geometry.full_page)
}

fn resolve_owner(
    node: usize,
    parents: &[Value],
    types: &[Value],
    names: &[Value],
    attrs: &[Value],
    strings: &[Value],
    hidden_ancestors: &HashSet<usize>,
) -> Option<(usize, bool)> {
    let mut first_el: Option<(usize, String)> = None;
    let mut block_owner: Option<usize> = None;
    let mut hops_from_first = 0usize;
    let (mut in_aside, mut saw_main, mut saw_header, mut in_h1) = (false, false, false, false);
    let mut ancestor = parents.get(node).and_then(Value::as_i64).unwrap_or(-1);
    while ancestor >= 0 {
        let a = ancestor as usize;
        let tag = names.get(a).map_or("", |v| string(strings, v));
        if hidden_ancestors.contains(&a)
            || tag.eq_ignore_ascii_case("head")
            || tag.eq_ignore_ascii_case("title")
            || tag.eq_ignore_ascii_case("nav")
            || tag.eq_ignore_ascii_case("footer")
            || is_non_content_tag(tag)
        {
            return None;
        }
        if types.get(a).and_then(Value::as_u64) == Some(1) {
            if first_el.is_none() {
                if tag.eq_ignore_ascii_case("button") || tag.eq_ignore_ascii_case("select") {
                    return None;
                }
                first_el = Some((a, tag.to_ascii_lowercase()));
                if is_block_tag(tag) {
                    block_owner = Some(a);
                    in_h1 = tag.eq_ignore_ascii_case("h1");
                }
            } else if block_owner.is_none() && hops_from_first < 4 {
                hops_from_first += 1;
                if tag.eq_ignore_ascii_case("button") || tag.eq_ignore_ascii_case("select") {
                    return None;
                }
                if first_el.as_ref().is_some_and(|(_, t)| is_inline_tag(t)) && is_block_tag(tag) {
                    block_owner = Some(a);
                    in_h1 = tag.eq_ignore_ascii_case("h1");
                }
            }
            if tag.eq_ignore_ascii_case("header") {
                saw_header = true;
            } else if tag.eq_ignore_ascii_case("article") || tag.eq_ignore_ascii_case("main") {
                saw_main = true;
            } else if !saw_main
                && (tag.eq_ignore_ascii_case("aside")
                    || attrs.get(a).is_some_and(|at| {
                        attr(at, strings, "role").eq_ignore_ascii_case("complementary")
                    }))
            {
                in_aside = true;
            }
        }
        let next = parents.get(a).and_then(Value::as_i64).unwrap_or(-1);
        if next == ancestor {
            break;
        }
        ancestor = next;
    }
    if saw_header && !saw_main && !in_h1 {
        return None;
    }
    let owner = if let Some(b) = block_owner {
        b
    } else if let Some((id, tag)) = first_el {
        if tag == "a" {
            return None;
        }
        id
    } else {
        return None;
    };
    Some((owner, in_aside))
}

#[cfg(test)]
#[path = "text_tests.rs"]
mod tests;
