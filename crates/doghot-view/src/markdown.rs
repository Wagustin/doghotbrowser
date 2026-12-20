use doghot_proto::View;
use std::collections::HashMap;

const MAX_BYTES: usize = 16_384;
const TRUNCATED: &str = "\n\n...[truncated]";

type Entry = (i32, i32, u8, &'static str, String, Option<String>);

fn merge(map: &mut HashMap<String, Entry>, mut item: Entry) {
    item.4 = item.4.trim().to_owned();
    let key = item.4.to_lowercase();
    if key.is_empty() || is_boilerplate_line(&key) {
        return;
    }
    map.entry(key)
        .and_modify(|e| {
            if (item.0, item.1) < (e.0, e.1) {
                (e.0, e.1) = (item.0, item.1);
            }
            if e.5.is_none() && item.5.is_some() {
                e.5 = item.5.take();
            }
            if item.2 > e.2 {
                (e.2, e.3) = (item.2, item.3);
            }
        })
        .or_insert(item);
}

pub fn to_markdown(view: &View) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut header = Vec::new();
    if !view.title.trim().is_empty() {
        header.push(format!("# {}", view.title.trim()));
    }
    if !view.url.trim().is_empty() {
        header.push(format!("URL: {}", view.url.trim()));
    }
    if !header.is_empty() {
        parts.push(header.join("\n"));
    }

    let mut map: HashMap<String, Entry> = HashMap::new();
    for b in &view.text {
        let role = b.role.to_ascii_lowercase();
        if is_boilerplate_role(&role) {
            continue;
        }
        let (rank, prefix) = match role.as_str() {
            "h1" => (2, "# "),
            "h2" => (2, "## "),
            "h3" => (2, "### "),
            "h4" | "h5" | "h6" => (2, "#### "),
            _ => (0, ""),
        };
        merge(&mut map, (b.y, b.x, rank, prefix, b.text.clone(), None));
    }
    for el in &view.elements {
        let href = el
            .href
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let (rank, prefix) = if el.role == "heading" {
            (2, "## ")
        } else if el.role == "link" && el.name.trim().chars().count() >= 18 {
            (1, "- ")
        } else if el.role == "link" && href.is_some() {
            let key = el.name.trim().to_lowercase();
            if let Some(e) = map.get_mut(&key) {
                if e.5.is_none() {
                    e.5 = href;
                }
            }
            continue;
        } else {
            continue;
        };
        merge(
            &mut map,
            (el.rect.y, el.rect.x, rank, prefix, el.name.clone(), href),
        );
    }
    let mut entries: Vec<Entry> = map.into_values().collect();
    entries.sort_by_key(|e| (e.0, e.1));
    for (_, _, _, prefix, text, href) in entries {
        let body = href.map_or(text.clone(), |h| format!("[{text}]({h})"));
        parts.push(format!("{prefix}{body}"));
    }

    let mut out = parts.join("\n\n");
    if out.len() > MAX_BYTES {
        let mut end = MAX_BYTES.saturating_sub(TRUNCATED.len());
        while end > 0 && !out.is_char_boundary(end) {
            end -= 1;
        }
        out.truncate(end);
        out.push_str(TRUNCATED);
    }
    out
}

fn is_boilerplate_role(role: &str) -> bool {
    matches!(role, "nav" | "footer" | "script" | "style" | "noscript")
}

fn is_boilerplate_line(lower: &str) -> bool {
    matches!(
        lower,
        "accept cookies"
            | "accept all cookies"
            | "reject all cookies"
            | "manage cookies"
            | "cookie settings"
            | "cookie policy"
            | "privacy policy"
            | "we use cookies"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn mk_view(title: &str, url: &str, text: serde_json::Value, els: serde_json::Value) -> View {
        serde_json::from_value(json!({
            "id": 1, "timestamp": "", "screen_width": 1280, "screen_height": 800,
            "state": "active", "focus": null, "scroll_x": 0, "scroll_y": 0, "scroll_height": 800,
            "url": url, "title": title, "elements": els, "text": text,
            "dialog": null, "pending": null
        }))
        .unwrap()
    }

    #[test]
    fn formats_headings_links_and_dedupes() {
        let text = json!([
            {"x": 0, "y": 0, "role": "nav", "text": "Home About"},
            {"x": 0, "y": 10, "role": "h1", "text": "Main Heading"},
            {"x": 0, "y": 20, "role": "h2", "text": "Sub Heading"},
            {"x": 0, "y": 30, "role": "h5", "text": "Deep Heading"},
            {"x": 0, "y": 50, "role": "p", "text": "Body copy."},
            {"x": 0, "y": 60, "role": "p", "text": "Body copy."},
            {"x": 0, "y": 70, "role": "p", "text": "Cookie Policy"},
            {"x": 0, "y": 80, "role": "footer", "text": "Copyright 2026"}
        ]);
        let els = json!([
            {"id": 1, "role": "link", "name": "Sub Heading", "rect": {"x": 0, "y": 20, "width": 100, "height": 20}, "value": null, "href": "https://example.com/sub"},
            {"id": 2, "role": "link", "name": "Breaking portal headline story", "rect": {"x": 0, "y": 40, "width": 100, "height": 20}, "value": null, "href": "https://example.com/news/1"},
            {"id": 3, "role": "heading", "name": "Section Lead", "rect": {"x": 0, "y": 45, "width": 100, "height": 20}, "value": null},
            {"id": 4, "role": "link", "name": "Short", "rect": {"x": 0, "y": 46, "width": 100, "height": 20}, "value": null, "href": "https://example.com/s"}
        ]);
        let md = to_markdown(&mk_view("Example", "https://example.com", text, els));
        assert_eq!(
            md,
            "# Example\nURL: https://example.com\n\n# Main Heading\n\n## [Sub Heading](https://example.com/sub)\n\n#### Deep Heading\n\n- [Breaking portal headline story](https://example.com/news/1)\n\n## Section Lead\n\nBody copy."
        );
    }

    #[test]
    fn truncates_on_utf8_boundary_within_limit() {
        let long = "é".repeat(12_000);
        let text = json!([{"x": 0, "y": 0, "role": "p", "text": long}]);
        let md = to_markdown(&mk_view("Long", "", text, json!([])));
        assert!(md.len() <= MAX_BYTES && md.ends_with("...[truncated]"));
    }
}
