use crate::roles::string;
use doghot_proto::TextBlock;
use serde_json::Value;
use std::collections::BTreeMap;

pub(super) struct GroupedText {
    pub content: String,
    pub x: i32,
    pub y: i32,
    pub in_aside: bool,
}

type CellRow = (i32, usize, i32, String, bool);
type TableRow = (i32, usize, i32, String);

fn find_table_row(
    node: usize,
    parents: &[Value],
    names: &[Value],
    strings: &[Value],
) -> Option<usize> {
    let mut cur = node;
    let mut saw_cell = false;
    for _ in 0..5 {
        let tag = names.get(cur).map_or("", |v| string(strings, v));
        if tag.eq_ignore_ascii_case("td") || tag.eq_ignore_ascii_case("th") {
            saw_cell = true;
        } else if tag.eq_ignore_ascii_case("tr") {
            return saw_cell.then_some(cur);
        } else if tag.eq_ignore_ascii_case("table") {
            return None;
        }
        let p = parents.get(cur).and_then(Value::as_i64).unwrap_or(-1);
        if p < 0 || p as usize == cur {
            return None;
        }
        cur = p as usize;
    }
    None
}

fn find_table(
    tr_node: usize,
    parents: &[Value],
    names: &[Value],
    strings: &[Value],
) -> Option<usize> {
    let mut cur = tr_node;
    for _ in 0..4 {
        let p = parents.get(cur).and_then(Value::as_i64).unwrap_or(-1);
        if p < 0 || p as usize == cur {
            return None;
        }
        cur = p as usize;
        let tag = names.get(cur).map_or("", |v| string(strings, v));
        if tag.eq_ignore_ascii_case("table") {
            return Some(cur);
        }
    }
    None
}

pub(super) fn collapse_tables(
    grouped: BTreeMap<usize, GroupedText>,
    parents: &[Value],
    names: &[Value],
    strings: &[Value],
    full_page: bool,
) -> Vec<TextBlock> {
    let mut rows: BTreeMap<usize, Vec<CellRow>> = BTreeMap::new();
    let mut singles: Vec<(usize, TextBlock)> = Vec::new();
    for (i, g) in grouped {
        let role = names
            .get(i)
            .map_or("", |v| string(strings, v))
            .to_ascii_lowercase();
        let cap = if role == "pre" || role == "code" {
            4096
        } else if full_page {
            600
        } else {
            320
        };
        let text: String = g.content.chars().take(cap).collect();
        if text.is_empty() {
            continue;
        }
        if let Some(tr) = find_table_row(i, parents, names, strings) {
            rows.entry(tr)
                .or_default()
                .push((g.x, i, g.y, text, g.in_aside));
        } else {
            let final_role = if g.in_aside { "aside".to_owned() } else { role };
            singles.push((
                i,
                TextBlock {
                    x: g.x,
                    y: g.y,
                    role: final_role,
                    text,
                },
            ));
        }
    }
    let mut tables: BTreeMap<usize, Vec<TableRow>> = BTreeMap::new();
    for (tr, mut cells) in rows {
        let ok =
            (2..=12).contains(&cells.len()) && cells.iter().all(|c| c.3.chars().count() <= 120);
        if ok {
            cells.sort_by_key(|c| (c.0, c.1));
            let x = cells.iter().map(|c| c.0).min().unwrap_or(0);
            let y = cells.iter().map(|c| c.2).min().unwrap_or(0);
            let joined = cells
                .into_iter()
                .map(|c| {
                    c.3.replace('|', "/")
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .collect::<Vec<_>>()
                .join(" | ");
            let line = format!("| {joined} |");
            if let Some(tbl) = find_table(tr, parents, names, strings) {
                tables.entry(tbl).or_default().push((y, tr, x, line));
            } else {
                singles.push((
                    tr,
                    TextBlock {
                        x,
                        y,
                        role: "tr".into(),
                        text: line,
                    },
                ));
            }
        } else {
            for (x, i, y, text, in_aside) in cells {
                let role = if in_aside { "aside" } else { "td" };
                singles.push((
                    i,
                    TextBlock {
                        x,
                        y,
                        role: role.into(),
                        text,
                    },
                ));
            }
        }
    }
    for (tbl, mut trows) in tables {
        trows.sort_by_key(|r| (r.0, r.1));
        let x = trows.iter().map(|r| r.2).min().unwrap_or(0);
        let y = trows.iter().map(|r| r.0).min().unwrap_or(0);
        let text = trows
            .into_iter()
            .map(|r| r.3)
            .collect::<Vec<_>>()
            .join("\n");
        singles.push((
            tbl,
            TextBlock {
                x,
                y,
                role: "table".into(),
                text,
            },
        ));
    }
    singles.sort_by_key(|(i, _)| *i);
    singles.into_iter().map(|(_, b)| b).collect()
}
