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
    pub whole_table: bool,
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

pub(super) fn merge(map: &mut HashMap<String, Entry>, mut item: Entry, unique_key: Option<String>) {
    item.text = item.text.trim().to_owned();
    let key = unique_key.unwrap_or_else(|| item.text.to_lowercase());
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
            e.whole_table = e.whole_table || item.whole_table;
        })
        .or_insert(item);
}

pub(super) fn bind_table_headings(entries: &mut Vec<Entry>) {
    let mut remove = vec![false; entries.len()];
    let mut order: Vec<usize> = (0..entries.len())
        .filter(|&i| entries[i].whole_table)
        .collect();
    order.sort_by_key(|&i| (entries[i].y, entries[i].x));
    for ti in order {
        let (ty, tx) = (entries[ti].y, entries[ti].x);
        let best = (0..entries.len())
            .filter(|&hi| {
                !remove[hi]
                    && !entries[hi].table
                    && entries[hi].rank == 2
                    && entries[hi].prefix != "# "
                    && ty - entries[hi].y > 0
                    && ty - entries[hi].y <= 90
                    && (tx - entries[hi].x).abs() <= 160
            })
            .min_by_key(|&hi| (ty - entries[hi].y) + (tx - entries[hi].x).abs());
        if let Some(hi) = best {
            let head = format!("{}{}", entries[hi].prefix, entries[hi].text);
            entries[ti].text = format!("{head}\n\n{}", entries[ti].text);
            entries[ti].y = entries[hi].y;
            entries[ti].x = entries[hi].x;
            remove[hi] = true;
        }
    }
    let mut idx = 0;
    entries.retain(|_| {
        let keep = !remove[idx];
        idx += 1;
        keep
    });
}

pub(super) fn render_entries(entries: &[Entry], parts: &mut Vec<String>) {
    let mut i = 0;
    while i < entries.len() {
        if entries[i].table && !entries[i].whole_table {
            let mut rows = Vec::new();
            while i < entries.len() && entries[i].table && !entries[i].whole_table {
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
