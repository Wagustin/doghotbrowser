use doghot_proto::{Element, Rect, TextBlock};
use serde_json::Value;

fn string<'a>(strings: &'a [Value], index: &Value) -> &'a str {
    index.as_u64().and_then(|i| strings.get(i as usize))
        .and_then(Value::as_str).unwrap_or("")
}

fn attr<'a>(attrs: &Value, strings: &'a [Value], name: &str) -> &'a str {
    attrs.as_array().into_iter().flatten().collect::<Vec<_>>()
        .chunks(2).find(|pair| string(strings, pair[0]) == name)
        .map(|pair| string(strings, pair[1])).unwrap_or("")
}

fn descendants(nodes: &Value, strings: &[Value], index: usize) -> String {
    let parents = nodes["parentIndex"].as_array();
    let types = nodes["nodeType"].as_array();
    let values = nodes["nodeValue"].as_array();
    let mut result = String::new();
    if let (Some(parents), Some(types), Some(values)) = (parents, types, values) {
        for i in 0..parents.len() {
            let mut parent = parents[i].as_i64();
            while let Some(p) = parent.filter(|p| *p >= 0) {
                if p as usize == index {
                    if types.get(i).and_then(Value::as_u64) == Some(3) {
                        result.push_str(string(strings, &values[i]));
                    }
                    break;
                }
                parent = parents.get(p as usize).and_then(Value::as_i64);
            }
        }
    }
    result.trim().to_string()
}

fn role(tag: &str, attrs: &Value, strings: &[Value], clickable: bool) -> Option<String> {
    let explicit = attr(attrs, strings, "role");
    if !explicit.is_empty() { return Some(explicit.into()); }
    let tag = tag.to_ascii_lowercase();
    let value = match tag.as_str() {
        "a" if !attr(attrs, strings, "href").is_empty() => "link",
        "button" => "button",
        "input" => match attr(attrs, strings, "type").to_ascii_lowercase().as_str() {
            "checkbox" => "checkbox", "radio" => "radio",
            "submit" | "button" | "reset" => "button",
            "search" => "searchbox",
            _ => "textbox",
        },
        "textarea" => "textbox", "select" => "combobox",
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => "heading",
        _ if clickable => "clickable",
        _ => return None,
    };
    Some(value.into())
}

fn label(nodes: &Value, strings: &[Value], index: usize, attrs: &Value) -> String {
    let id = attr(attrs, strings, "id");
    let parents = nodes["parentIndex"].as_array();
    let names = nodes["nodeName"].as_array();
    let attributes = nodes["attributes"].as_array();
    if let (Some(parents), Some(names), Some(attributes)) = (parents, names, attributes) {
        for i in 0..parents.len() {
            let is_label = string(strings, &names[i]).eq_ignore_ascii_case("label");
            let wraps = (0..parents.len()).any(|child| {
                parents[child].as_i64() == Some(i as i64)
                    && child == index
            }) || (0..parents.len()).any(|child| {
                let mut parent = parents[child].as_i64();
                while let Some(p) = parent.filter(|p| *p >= 0) {
                    if p as usize == i { return child == index; }
                    parent = parents.get(p as usize).and_then(Value::as_i64);
                }
                false
            });
            let for_id = !id.is_empty() && attr(&attributes[i], strings, "for") == id;
            if is_label && (wraps || for_id) { return descendants(nodes, strings, i); }
        }
    }
    String::new()
}

pub(super) fn parse(value: &Value, width: f64, height: f64, sx: f64, sy: f64)
    -> (Vec<Element>, Vec<TextBlock>)
{
    let mut elements = Vec::new();
    let mut text = Vec::new();
    let Some(doc) = value["documents"].as_array().and_then(|d| d.first()) else {
        return (elements, text);
    };
    let nodes = &doc["nodes"];
    let strings = value["strings"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let clickable: Vec<usize> = nodes["isClickable"]["index"].as_array().into_iter()
        .flatten().filter_map(Value::as_u64).map(|i| i as usize).collect();
    let (Some(indices), Some(bounds)) = (doc["layout"]["nodeIndex"].as_array(),
        doc["layout"]["bounds"].as_array()) else { return (elements, text); };
    let mut found = Vec::new();
    for (layout_pos, (idx, bounds)) in indices.iter().zip(bounds).enumerate() {
        let Some(i) = idx.as_u64().map(|n| n as usize) else { continue; };
        let Some(b) = bounds.as_array() else { continue; };
        if b.len() < 4 || nodes["nodeType"][i].as_u64() != Some(1) { continue; }
        let (x,y,w,h) = (b[0].as_f64().unwrap_or(0.), b[1].as_f64().unwrap_or(0.),
            b[2].as_f64().unwrap_or(0.), b[3].as_f64().unwrap_or(0.));
        if w <= 0. || h <= 0. || x - sx + w <= 0. || y - sy + h <= 0.
            || x - sx >= width || y - sy >= height { continue; }
        let tag = string(strings, &nodes["nodeName"][i]);
        let attrs = &nodes["attributes"][i];
        let visible = descendants(nodes, strings, i);
        let control = matches!(tag.to_ascii_lowercase().as_str(), "input" | "textarea");
        if let Some(r) = role(tag, attrs, strings, clickable.contains(&i)) {
            let mut name = attr(attrs, strings, "aria-label").to_string();
            if name.is_empty() { name = attr(attrs, strings, "placeholder").into(); }
            if name.is_empty() { name = attr(attrs, strings, "title").into(); }
            if name.is_empty() && control { name = label(nodes, strings, i, attrs); }
            if name.is_empty() { name = visible; }
            let mut value_text = String::new();
            for key in ["inputValue", "textValue"] {
                let group = &nodes[key];
                if let Some(pos) = group["index"].as_array().into_iter().flatten()
                    .position(|n| n.as_u64() == Some(i as u64))
                {
                    value_text = string(strings, &group["value"][pos]).into();
                    if !value_text.is_empty() { break; }
                }
            }
            found.push((y - sy, x - sx, Element { id: 0, role: r,
                name: name.chars().take(80).collect(), rect: Rect {
                    x: (x-sx) as i32, y: (y-sy) as i32, width: w as u32, height: h as u32 },
                states: Vec::new(), value: (!value_text.is_empty()).then_some(value_text) }));
        }
        let lower = tag.to_ascii_lowercase();
        if matches!(lower.as_str(), "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
            && !visible.is_empty()
        {
            text.push(TextBlock { x: (x-sx) as i32, y: (y-sy) as i32,
                role: lower, text: visible });
        }
        let _ = layout_pos;
    }
    found.sort_by(|a,b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    elements = found.into_iter().enumerate().map(|(i,(_,_,mut e))| {e.id=i as u32+1;e}).collect();
    (elements, text)
}
