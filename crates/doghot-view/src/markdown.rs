#[path = "markdown_entry.rs"]
mod entry;
use doghot_proto::View;
use entry::{bind_table_headings, merge, render_entries, Entry};
use std::collections::HashMap;

const MAX_BYTES: usize = 16_384;
const TRUNCATED: &str = "\n\n...[truncated]";

pub fn to_markdown(view: &View) -> String {
    let mut parts = Vec::new();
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

    let main_x_limit = (view.screen_width as f64 * 0.55) as i32;
    let main_y: Vec<i32> = view
        .text
        .iter()
        .filter(|b| {
            b.role.eq_ignore_ascii_case("p") && b.text.chars().count() >= 80 && b.x < main_x_limit
        })
        .map(|b| b.y)
        .collect();
    let rail_base = (main_y.len() >= 3).then(|| {
        let min_y = main_y.iter().copied().min().unwrap_or(0);
        let max_y = main_y.iter().copied().max().unwrap_or(0);
        ((view.screen_width as f64 * 0.62) as i32, min_y, max_y)
    });

    let mut map: HashMap<String, Entry> = HashMap::new();
    for (idx, b) in view.text.iter().enumerate() {
        let role = b.role.to_ascii_lowercase();
        if matches!(
            role.as_str(),
            "nav" | "footer" | "script" | "style" | "noscript"
        ) {
            continue;
        }
        let (rank, prefix) = match role.as_str() {
            "h1" => (2, "# "),
            "h2" => (2, "## "),
            "h3" => (2, "### "),
            "h4" | "h5" | "h6" => (2, "#### "),
            _ => (0, ""),
        };
        let whole_table = role == "table";
        let unique_key = whole_table.then(|| format!("__table_{}_{}_{}", b.y, b.x, idx));
        merge(
            &mut map,
            Entry {
                y: b.y,
                x: b.x,
                rank,
                prefix,
                text: b.text.clone(),
                href: None,
                aside: role == "aside",
                table: role == "tr" || whole_table,
                whole_table,
            },
            unique_key,
        );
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
            if let Some(e) = map.get_mut(&el.name.trim().to_lowercase()) {
                if e.href.is_none() {
                    e.href = href;
                }
            }
            continue;
        } else {
            continue;
        };
        merge(
            &mut map,
            Entry {
                y: el.rect.y,
                x: el.rect.x,
                rank,
                prefix,
                text: el.name.clone(),
                href,
                aside: false,
                table: false,
                whole_table: false,
            },
            None,
        );
    }
    let mut entries: Vec<Entry> = map.into_values().collect();
    bind_table_headings(&mut entries);
    let article_h1_y = rail_base.and_then(|(_, _, max_p_y)| {
        entries
            .iter()
            .filter(|e| e.rank == 2 && e.prefix == "# " && !e.aside && e.y < max_p_y)
            .map(|e| e.y)
            .min()
    });
    let rail = rail_base.map(|(rx, min_p_y, max_p_y)| {
        let y0 = article_h1_y.map_or(min_p_y - 120, |hy| hy.min(min_p_y) - 40);
        (rx, y0, max_p_y + 120)
    });
    let (mut main_entries, mut aside_entries) = (Vec::new(), Vec::new());
    for mut e in entries {
        if article_h1_y.is_some_and(|hy| e.prefix != "# " && e.y < hy - 20) {
            continue;
        }
        let in_rail =
            rail.is_some_and(|(rx, y0, y1)| !e.table && e.x >= rx && e.y >= y0 && e.y <= y1);
        if e.aside || in_rail {
            e.aside = true;
            aside_entries.push(e);
        } else {
            main_entries.push(e);
        }
    }
    main_entries.sort_by_key(|e| (e.y, e.x));
    aside_entries.sort_by_key(|e| (e.y, e.x));
    render_entries(&main_entries, &mut parts);
    if !aside_entries.is_empty() {
        parts.push("## Related / Sidebar".into());
        render_entries(&aside_entries, &mut parts);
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

#[cfg(test)]
#[path = "markdown_tests.rs"]
mod tests;
