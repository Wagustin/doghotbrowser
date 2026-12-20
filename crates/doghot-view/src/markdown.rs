use doghot_proto::View;
use std::collections::HashSet;

const MAX_BYTES: usize = 16_384;
const TRUNCATED: &str = "\n\n...[truncated]";

pub fn to_markdown(view: &View) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut header = Vec::new();
    let title = view.title.trim();
    if !title.is_empty() {
        header.push(format!("# {title}"));
    }
    let url = view.url.trim();
    if !url.is_empty() {
        header.push(format!("URL: {url}"));
    }
    if !header.is_empty() {
        parts.push(header.join("\n"));
    }

    let mut seen = HashSet::new();
    for block in &view.text {
        let role = block.role.to_ascii_lowercase();
        if is_boilerplate_role(&role) {
            continue;
        }
        let text = block.text.trim();
        if text.is_empty() {
            continue;
        }
        let key = text.to_lowercase();
        if is_boilerplate_line(&key) || !seen.insert(key) {
            continue;
        }
        let line = match role.as_str() {
            "h1" => format!("# {text}"),
            "h2" => format!("## {text}"),
            "h3" => format!("### {text}"),
            "h4" | "h5" | "h6" => format!("#### {text}"),
            _ => text.to_owned(),
        };
        parts.push(line);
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
    use doghot_proto::{RestState, TextBlock};

    fn empty_view(title: &str, url: &str, text: Vec<TextBlock>) -> View {
        View {
            id: 1,
            timestamp: String::new(),
            screen_width: 1280,
            screen_height: 800,
            state: RestState::Active,
            focus: None,
            scroll_x: 0,
            scroll_y: 0,
            scroll_height: 800,
            url: url.into(),
            title: title.into(),
            tabs: Vec::new(),
            elements: Vec::new(),
            text,
            dialog: None,
            pending: None,
        }
    }

    fn blk(role: &str, text: &str) -> TextBlock {
        TextBlock {
            x: 0,
            y: 0,
            role: role.into(),
            text: text.into(),
        }
    }

    #[test]
    fn formats_headings_and_skips_boilerplate_and_duplicates() {
        let view = empty_view(
            "Example",
            "https://example.com",
            vec![
                blk("nav", "Home About"),
                blk("h1", "Main Heading"),
                blk("h2", "Sub Heading"),
                blk("h5", "Deep Heading"),
                blk("p", "Body copy."),
                blk("p", "Body copy."),
                blk("p", "Cookie Policy"),
                blk("footer", "Copyright 2026"),
            ],
        );
        let md = to_markdown(&view);
        assert_eq!(
            md,
            "# Example\nURL: https://example.com\n\n# Main Heading\n\n## Sub Heading\n\n#### Deep Heading\n\nBody copy."
        );
    }

    #[test]
    fn truncates_on_utf8_boundary_within_limit() {
        let long = "é".repeat(12_000);
        let view = empty_view("Long", "", vec![blk("p", &long)]);
        let md = to_markdown(&view);
        assert!(md.len() <= MAX_BYTES);
        assert!(md.ends_with("...[truncated]"));
    }
}
