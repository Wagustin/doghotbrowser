use serde_json::Value;

pub(super) fn string<'a>(strings: &'a [Value], index: &Value) -> &'a str {
    index
        .as_u64()
        .and_then(|i| strings.get(i as usize))
        .and_then(Value::as_str)
        .unwrap_or("")
}

pub(super) fn attr<'a>(attrs: &Value, strings: &'a [Value], name: &str) -> &'a str {
    attrs
        .as_array()
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .chunks(2)
        .find(|pair| string(strings, pair[0]) == name)
        .map(|pair| string(strings, pair[1]))
        .unwrap_or("")
}

pub(super) fn descendants(nodes: &Value, strings: &[Value], index: usize) -> String {
    let (parents, types, values) = (
        nodes["parentIndex"].as_array(),
        nodes["nodeType"].as_array(),
        nodes["nodeValue"].as_array(),
    );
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

pub(super) fn role(tag: &str, attrs: &Value, strings: &[Value], clickable: bool) -> Option<String> {
    let explicit = attr(attrs, strings, "role");
    if !explicit.is_empty() {
        return Some(explicit.into());
    }
    let value = match tag.to_ascii_lowercase().as_str() {
        "a" if !attr(attrs, strings, "href").is_empty() => "link",
        "button" => "button",
        "input" => match attr(attrs, strings, "type").to_ascii_lowercase().as_str() {
            "checkbox" => "checkbox",
            "radio" => "radio",
            "submit" | "button" | "reset" => "button",
            "search" => "searchbox",
            _ => "textbox",
        },
        "textarea" => "textbox",
        "select" => "combobox",
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => "heading",
        _ if clickable => "clickable",
        _ => return None,
    };
    Some(value.into())
}

pub(super) fn label(nodes: &Value, strings: &[Value], index: usize, attrs: &Value) -> String {
    let id = attr(attrs, strings, "id");
    let (parents, names, attributes) = (
        nodes["parentIndex"].as_array(),
        nodes["nodeName"].as_array(),
        nodes["attributes"].as_array(),
    );
    if let (Some(parents), Some(names), Some(attributes)) = (parents, names, attributes) {
        for i in 0..parents.len() {
            let is_label = string(strings, &names[i]).eq_ignore_ascii_case("label");
            let wraps = (0..parents.len()).any(|child| {
                let mut parent = parents[child].as_i64();
                while let Some(p) = parent.filter(|p| *p >= 0) {
                    if p as usize == i {
                        return child == index;
                    }
                    parent = parents.get(p as usize).and_then(Value::as_i64);
                }
                false
            });
            let for_id = !id.is_empty() && attr(&attributes[i], strings, "for") == id;
            if is_label && (wraps || for_id) {
                return descendants(nodes, strings, i);
            }
        }
    }
    String::new()
}
