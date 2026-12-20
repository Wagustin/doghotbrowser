use super::dom::{is_non_content_tag, slice};
use super::roles::{attr, string};
use super::snapshot::Geometry;
#[path = "text_tables.rs"]
mod tables;
use doghot_proto::TextBlock;
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use tables::{collapse_tables, GroupedText};

pub(super) fn blocks(
    doc: &Value,
    strings: &[Value],
    indices: &[Value],
    bounds: &[Value],
    geometry: &Geometry,
    hidden_ancestors: &HashSet<usize>,
) -> Vec<TextBlock> {
    let nodes = &doc["nodes"];
    let parents = slice(&nodes["parentIndex"]);
    let types = slice(&nodes["nodeType"]);
    let values = slice(&nodes["nodeValue"]);
    let names = slice(&nodes["nodeName"]);
    let attrs = slice(&nodes["attributes"]);
    let mut grouped: BTreeMap<usize, GroupedText> = BTreeMap::new();
    for (layout_i, node) in indices.iter().filter_map(Value::as_u64).enumerate() {
        let i = node as usize;
        if types.get(i).and_then(Value::as_u64) != Some(3) {
            continue;
        }
        let raw = string(strings, values.get(i).unwrap_or(&Value::Null)).trim();
        if raw.is_empty() {
            continue;
        }
        let Some(b) = bounds.get(layout_i).and_then(Value::as_array) else {
            continue;
        };
        if b.len() < 4 {
            continue;
        }
        let dy = b[1].as_f64().unwrap_or(0.0);
        let vy = dy - geometry.scroll_y;
        let (bw, bh) = (b[2].as_f64().unwrap_or(0.0), b[3].as_f64().unwrap_or(0.0));
        if bw <= 2.0 || bh <= 2.0 || dy + bh <= -10.0 {
            continue;
        }
        if !geometry.full_page
            && geometry.height > 0.0
            && (vy + bh < -80.0 || vy > geometry.height + 160.0)
        {
            continue;
        }
        let mut nearest: Option<usize> = None;
        let (mut skip, mut in_aside, mut saw_main) = (false, false, false);
        let mut ancestor = parents.get(i).and_then(Value::as_i64).unwrap_or(-1);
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
                skip = true;
                break;
            }
            if types.get(a).and_then(Value::as_u64) == Some(1) {
                if nearest.is_none() {
                    if tag.eq_ignore_ascii_case("a")
                        || tag.eq_ignore_ascii_case("button")
                        || tag.eq_ignore_ascii_case("select")
                    {
                        skip = true;
                        break;
                    }
                    nearest = Some(a);
                }
                if tag.eq_ignore_ascii_case("article") || tag.eq_ignore_ascii_case("main") {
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
        if skip {
            continue;
        }
        if let Some(a) = nearest {
            let vx = b[0].as_f64().unwrap_or(0.0) - geometry.scroll_x;
            let entry = grouped.entry(a).or_insert_with(|| GroupedText {
                content: String::new(),
                x: (vx * geometry.zoom).round() as i32 + geometry.off_x,
                y: (vy * geometry.zoom).round() as i32 + geometry.off_y,
                in_aside,
            });
            if !entry.content.is_empty() {
                entry.content.push(' ');
            }
            entry.content.push_str(raw);
        }
    }
    collapse_tables(grouped, parents, names, strings, geometry.full_page)
}
