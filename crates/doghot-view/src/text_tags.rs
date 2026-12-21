pub(super) fn clean_text(raw: &str) -> String {
    raw.chars()
        .filter(|c| !matches!(*c, '\u{00AD}' | '\u{200B}'))
        .collect()
}

pub(super) fn is_inline_tag(tag: &str) -> bool {
    matches!(
        tag.to_ascii_lowercase().as_str(),
        "a" | "strong"
            | "b"
            | "em"
            | "i"
            | "span"
            | "small"
            | "mark"
            | "abbr"
            | "cite"
            | "sup"
            | "sub"
            | "time"
            | "u"
            | "s"
    )
}

pub(super) fn is_block_tag(tag: &str) -> bool {
    matches!(
        tag.to_ascii_lowercase().as_str(),
        "p" | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "li"
            | "blockquote"
            | "td"
            | "th"
            | "figcaption"
            | "dd"
            | "dt"
            | "pre"
    )
}
