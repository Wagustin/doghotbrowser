use super::snapshot::Geometry;
use super::roles::string;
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
    let parents = nodes["parentIndex"].as_array().cloned().unwrap_or_default();
    let types = nodes["nodeType"].as_array().cloned().unwrap_or_default();
    let values = nodes["nodeValue"].as_array().cloned().unwrap_or_default();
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
        let mut ancestor = parents.get(i).and_then(Value::as_i64).unwrap_or(-1);
        while ancestor >= 0 {
            let a = ancestor as usize;
            let tag = string(strings, &nodes["nodeName"][a]).to_ascii_lowercase();
            if matches!(
                tag.as_str(),
                "head" | "title" | "script" | "style" | "noscript" | "template"
            ) {
                break;
            }
            if types.get(a).and_then(Value::as_u64) == Some(1) {
                if matches!(tag.as_str(), "a" | "button" | "select") {
                    break;
                }
                let entry = grouped.entry(a).or_insert_with(|| {
                    (
                        String::new(),
                        ((b[0].as_f64().unwrap_or(0.) - geometry.scroll_x) * geometry.zoom).round()
                            as i32
                            + geometry.off_x,
                        ((b[1].as_f64().unwrap_or(0.) - geometry.scroll_y) * geometry.zoom).round()
                            as i32
                            + geometry.off_y,
                    )
                });
                if !entry.0.is_empty() {
                    entry.0.push(' ');
                }
                entry.0.push_str(raw);
                break;
            }
            ancestor = parents.get(a).and_then(Value::as_i64).unwrap_or(-1);
        }
    }
    grouped
        .into_iter()
        .filter_map(|(i, (content, x, y))| {
            let text: String = content.chars().take(1000).collect();
            (!text.is_empty()).then(|| TextBlock {
                x,
                y,
                role: string(strings, &nodes["nodeName"][i]).to_ascii_lowercase(),
                text,
            })
        })
        .collect()
}
