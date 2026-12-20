use super::dom::{is_non_content_tag, slice};
use super::roles::string;
use super::snapshot::Geometry;
use doghot_proto::TextBlock;
use serde_json::Value;
use std::collections::BTreeMap;

pub(super) fn blocks(
    doc: &Value,
    strings: &[Value],
    indices: &[Value],
    bounds: &[Value],
    geometry: &Geometry,
) -> Vec<TextBlock> {
    let nodes = &doc["nodes"];
    let parents = slice(&nodes["parentIndex"]);
    let types = slice(&nodes["nodeType"]);
    let values = slice(&nodes["nodeValue"]);
    let names = slice(&nodes["nodeName"]);
    let mut grouped: BTreeMap<usize, (String, i32, i32)> = BTreeMap::new();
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
        let vy = b[1].as_f64().unwrap_or(0.0) - geometry.scroll_y;
        let bw = b[2].as_f64().unwrap_or(0.0);
        let bh = b[3].as_f64().unwrap_or(0.0);
        if bw <= 2.0 || bh <= 2.0 {
            continue;
        }
        if !geometry.full_page
            && geometry.height > 0.0
            && (vy + bh < -80.0 || vy > geometry.height + 160.0)
        {
            continue;
        }
        let mut ancestor = parents.get(i).and_then(Value::as_i64).unwrap_or(-1);
        while ancestor >= 0 {
            let a = ancestor as usize;
            let tag = names.get(a).map_or("", |v| string(strings, v));
            if tag.eq_ignore_ascii_case("head")
                || tag.eq_ignore_ascii_case("title")
                || is_non_content_tag(tag)
            {
                break;
            }
            if types.get(a).and_then(Value::as_u64) == Some(1) {
                if tag.eq_ignore_ascii_case("a")
                    || tag.eq_ignore_ascii_case("button")
                    || tag.eq_ignore_ascii_case("select")
                {
                    break;
                }
                let vx = b[0].as_f64().unwrap_or(0.0) - geometry.scroll_x;
                let entry = grouped.entry(a).or_insert_with(|| {
                    (
                        String::new(),
                        (vx * geometry.zoom).round() as i32 + geometry.off_x,
                        (vy * geometry.zoom).round() as i32 + geometry.off_y,
                    )
                });
                if !entry.0.is_empty() {
                    entry.0.push(' ');
                }
                entry.0.push_str(raw);
                break;
            }
            let next = parents.get(a).and_then(Value::as_i64).unwrap_or(-1);
            if next == ancestor {
                break;
            }
            ancestor = next;
        }
    }
    grouped
        .into_iter()
        .filter_map(|(i, (content, x, y))| {
            let role = names
                .get(i)
                .map_or("", |v| string(strings, v))
                .to_ascii_lowercase();
            let cap = if role == "pre" || role == "code" {
                4096
            } else if geometry.full_page {
                600
            } else {
                320
            };
            let text: String = content.chars().take(cap).collect();
            (!text.is_empty()).then_some(TextBlock { x, y, role, text })
        })
        .collect()
}
