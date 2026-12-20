use serde_json::Value;

pub(super) fn string<'a>(strings: &'a [Value], index: &Value) -> &'a str {
    index
        .as_u64()
        .and_then(|i| strings.get(i as usize))
        .and_then(Value::as_str)
        .unwrap_or("")
}

pub(super) fn attr<'a>(attrs: &Value, strings: &'a [Value], name: &str) -> &'a str {
    let Some(list) = attrs.as_array() else {
        return "";
    };
    for pair in list.as_chunks::<2>().0 {
        if string(strings, &pair[0]) == name {
            return string(strings, &pair[1]);
        }
    }
    ""
}

pub(super) fn has_attr(attrs: &Value, strings: &[Value], name: &str) -> bool {
    let Some(list) = attrs.as_array() else {
        return false;
    };
    list.as_chunks::<2>()
        .0
        .iter()
        .any(|pair| string(strings, &pair[0]).eq_ignore_ascii_case(name))
}

pub(super) fn role(tag: &str, attrs: &Value, strings: &[Value], clickable: bool) -> Option<String> {
    let explicit = attr(attrs, strings, "role");
    if !explicit.is_empty() {
        if explicit.eq_ignore_ascii_case("presentation") || explicit.eq_ignore_ascii_case("none") {
            return None;
        }
        return Some(explicit.into());
    }
    if attr(attrs, strings, "aria-modal").eq_ignore_ascii_case("true") {
        return Some("dialog".into());
    }
    let value = match tag.to_ascii_lowercase().as_str() {
        "a" if !attr(attrs, strings, "href").is_empty() => "link",
        "button" => "button",
        "dialog" if has_attr(attrs, strings, "open") => "dialog",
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
