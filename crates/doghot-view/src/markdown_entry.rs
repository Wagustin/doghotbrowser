use std::collections::HashMap;

pub(super) struct Entry {
    pub y: i32,
    pub x: i32,
    pub rank: u8,
    pub prefix: &'static str,
    pub text: String,
    pub href: Option<String>,
    pub aside: bool,
    pub table: bool,
}

impl Entry {
    pub(super) fn format(&self) -> String {
        let body = self
            .href
            .as_ref()
            .map_or_else(|| self.text.clone(), |h| format!("[{}]({h})", self.text));
        format!("{}{body}", self.prefix)
    }
}

pub(super) fn merge(map: &mut HashMap<String, Entry>, mut item: Entry) {
    item.text = item.text.trim().to_owned();
    let key = item.text.to_lowercase();
    if key.is_empty() || is_boilerplate_line(&key) {
        return;
    }
    map.entry(key)
        .and_modify(|e| {
            if (item.y, item.x) < (e.y, e.x) {
                (e.y, e.x) = (item.y, item.x);
            }
            if e.href.is_none() && item.href.is_some() {
                e.href = item.href.take();
            }
            if item.rank > e.rank {
                (e.rank, e.prefix) = (item.rank, item.prefix);
            }
            e.aside = e.aside && item.aside;
            e.table = e.table || item.table;
        })
        .or_insert(item);
}

pub(super) fn render_entries(entries: &[Entry], parts: &mut Vec<String>) {
    let mut i = 0;
    while i < entries.len() {
        if entries[i].table {
            let mut rows = Vec::new();
            while i < entries.len() && entries[i].table {
                rows.push(entries[i].format());
                i += 1;
            }
            parts.push(rows.join("\n"));
        } else {
            parts.push(entries[i].format());
            i += 1;
        }
    }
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
