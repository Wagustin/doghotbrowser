use super::roles::{attr, descendants, label, role, string};
use super::text::blocks;
use doghot_proto::{Element, Rect, TextBlock};
use serde_json::Value;

pub(super) struct Geometry {
    pub width: f64,
    pub height: f64,
    pub scroll_x: f64,
    pub scroll_y: f64,
    pub zoom: f64,
    pub off_x: i32,
    pub off_y: i32,
}

pub(super) fn parse(value: &Value, geometry: &Geometry) -> (Vec<Element>, Vec<TextBlock>) {
    let mut text = Vec::new();
    let Some(doc) = value["documents"].as_array().and_then(|d| d.first()) else {
        return (Vec::new(), text);
    };
    let nodes = &doc["nodes"];
    let strings = value["strings"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let clickable: Vec<usize> = nodes["isClickable"]["index"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_u64)
        .map(|i| i as usize)
        .collect();
    let (Some(indices), Some(bounds)) = (
        doc["layout"]["nodeIndex"].as_array(),
        doc["layout"]["bounds"].as_array(),
    ) else {
        return (Vec::new(), text);
    };
    let mut found = Vec::new();
    for (idx, bounds) in indices.iter().zip(bounds) {
        let Some(i) = idx.as_u64().map(|n| n as usize) else {
            continue;
        };
        let Some(b) = bounds.as_array() else {
            continue;
        };
        if b.len() < 4 || nodes["nodeType"][i].as_u64() != Some(1) {
            continue;
        }
        let (x, y, w, h) = (
            b[0].as_f64().unwrap_or(0.),
            b[1].as_f64().unwrap_or(0.),
            b[2].as_f64().unwrap_or(0.),
            b[3].as_f64().unwrap_or(0.),
        );
        if w <= 0.
            || h <= 0.
            || x - geometry.scroll_x + w <= 0.
            || y - geometry.scroll_y + h <= 0.
            || x - geometry.scroll_x >= geometry.width
            || y - geometry.scroll_y >= geometry.height
        {
            continue;
        }
        let tag = string(strings, &nodes["nodeName"][i]);
        let attrs = &nodes["attributes"][i];
        let visible = descendants(nodes, strings, i);
        let control = matches!(tag.to_ascii_lowercase().as_str(), "input" | "textarea");
        if let Some(r) = role(tag, attrs, strings, clickable.contains(&i)) {
            let mut name = attr(attrs, strings, "aria-label").to_string();
            if name.is_empty() {
                name = attr(attrs, strings, "placeholder").into();
            }
            if name.is_empty() {
                name = attr(attrs, strings, "title").into();
            }
            if name.is_empty() && control {
                name = label(nodes, strings, i, attrs);
            }
            if name.is_empty() {
                name.clone_from(&visible);
            }
            let mut value_text = String::new();
            for key in ["inputValue", "textValue"] {
                let group = &nodes[key];
                if let Some(pos) = group["index"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .position(|n| n.as_u64() == Some(i as u64))
                {
                    value_text = string(strings, &group["value"][pos]).into();
                    if !value_text.is_empty() {
                        break;
                    }
                }
            }
            if tag.eq_ignore_ascii_case("select") {
                let selected = nodes["optionSelected"]["index"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_u64)
                    .find(|option| {
                        let option = *option as usize;
                        let mut parent = nodes["parentIndex"][option].as_i64().unwrap_or(-1);
                        while parent >= 0 {
                            if parent as usize == i {
                                return true;
                            }
                            parent = nodes["parentIndex"][parent as usize].as_i64().unwrap_or(-1);
                        }
                        false
                    });
                if let Some(option) = selected {
                    value_text = descendants(nodes, strings, option as usize);
                }
            }
            found.push((
                y - geometry.scroll_y,
                x - geometry.scroll_x,
                Element {
                    id: 0,
                    role: r,
                    name: name.chars().take(80).collect(),
                    rect: Rect {
                        x: ((x - geometry.scroll_x) * geometry.zoom).round() as i32
                            + geometry.off_x,
                        y: ((y - geometry.scroll_y) * geometry.zoom).round() as i32
                            + geometry.off_y,
                        width: (w * geometry.zoom).round() as u32,
                        height: (h * geometry.zoom).round() as u32,
                    },
                    states: Vec::new(),
                    value: if tag.eq_ignore_ascii_case("input")
                        && attr(attrs, strings, "type").eq_ignore_ascii_case("password")
                    {
                        (!value_text.is_empty()).then(|| "••••••".to_owned())
                    } else {
                        (!value_text.is_empty()).then_some(value_text)
                    },
                },
            ));
        }
    }
    text = blocks(doc, strings, indices, bounds, geometry);
    found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let elements = found
        .into_iter()
        .enumerate()
        .map(|(i, (_, _, mut e))| {
            e.id = i as u32 + 1;
            e
        })
        .collect();
    (elements, text)
}

#[cfg(test)]
#[path = "snapshot_tests.rs"]
mod tests;
