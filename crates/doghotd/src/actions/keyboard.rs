use super::target::next_seed;
use doghot_human::{typing_plan, typing_plan_with_pace, Pace};
use std::{sync::Arc, time::Duration};

pub(super) async fn clear_focused(
    display: &Arc<doghot_x11::input::Display>,
    pace: Pace,
) -> Result<(), String> {
    let hold = Duration::from_millis(pace.key_hold_ms());
    if display.pointer().1 < 100 {
        display.move_to(640, 450);
    }
    display.focus_under_pointer();
    let (ctrl, a, bs) = (0xffe3_u32, 0x0061_u32, 0xff08_u32);
    display.key(ctrl, true).map_err(|e| format!("{e:?}"))?;
    display.key(a, true).map_err(|e| format!("{e:?}"))?;
    tokio::time::sleep(hold).await;
    display.key(a, false).map_err(|e| format!("{e:?}"))?;
    display.key(ctrl, false).map_err(|e| format!("{e:?}"))?;
    tokio::time::sleep(hold).await;
    display.key(bs, true).map_err(|e| format!("{e:?}"))?;
    tokio::time::sleep(hold).await;
    display.key(bs, false).map_err(|e| format!("{e:?}"))
}

/// Replays key press/release events on an absolute clock so human key-rollover overlaps cleanly.
pub(super) async fn type_text(
    display: &Arc<doghot_x11::input::Display>,
    text: &str,
    pace: Pace,
    wpm: Option<u32>,
) -> Result<usize, String> {
    if display.pointer().1 < 100 {
        display.move_to(640, 450);
    }
    display.focus_under_pointer();
    let plan = match wpm {
        Some(w) => typing_plan(text, w, next_seed()),
        None => typing_plan_with_pace(text, next_seed(), pace),
    };
    // Text is typed in runs that need at most 16 borrowed keycodes each.
    let mut start_at = 0;
    while start_at < plan.len() {
        let mut distinct: Vec<char> = Vec::new();
        let mut end = start_at;
        while end < plan.len() {
            let ch = plan[end].ch;
            if !ch.is_ascii() && !distinct.contains(&ch) {
                if distinct.len() == 16 {
                    break;
                }
                distinct.push(ch);
            }
            end += 1;
        }
        type_run(display, &plan[start_at..end]).await?;
        start_at = end;
    }
    Ok(plan.len())
}

/// Returns the borrowed keycodes even if the action is dropped half way.
struct Borrowed<'a>(&'a doghot_x11::input::Display, Vec<u8>);

impl Drop for Borrowed<'_> {
    fn drop(&mut self) {
        if !self.1.is_empty() {
            let _ = self.0.unmap(&self.1);
        }
    }
}

async fn type_run(
    display: &Arc<doghot_x11::input::Display>,
    plan: &[doghot_human::KeyEvent],
) -> Result<(), String> {
    let symbols: Vec<u32> = plan
        .iter()
        .map(|ev| doghot_x11::keys::keysym_for_char(ev.ch))
        .collect();
    let codes = display
        .map_missing(&symbols)
        .map_err(|e| format!("cannot map characters: {e:?}"))?;
    let borrowed = Borrowed(display, codes);
    // Chromium has to see the new keymap before the first key arrives.
    if !borrowed.1.is_empty() {
        tokio::time::sleep(Duration::from_millis(60)).await;
    }
    let first = plan.first().map_or(0, |ev| ev.down_ms);
    let mut timeline: Vec<(u32, u32, bool)> = Vec::with_capacity(plan.len() * 2);
    for (ev, sym) in plan.iter().zip(&symbols) {
        let down_at = ev.down_ms.saturating_sub(first);
        timeline.push((down_at, *sym, true));
        timeline.push((down_at.saturating_add(ev.hold_ms), *sym, false));
    }
    // Sort by time; if a release and press share the exact tick, emit release first.
    timeline.sort_by_key(|&(t, _, down)| (t, down));
    let start = tokio::time::Instant::now();
    for (t_ms, sym, down) in timeline {
        let target = start + Duration::from_millis(t_ms as u64);
        if tokio::time::Instant::now() < target {
            tokio::time::sleep_until(target).await;
        }
        display
            .key(sym, down)
            .map_err(|e| format!("cannot type character: {e:?}"))?;
    }
    // Unmapping too early turns the last characters into nothing.
    if !borrowed.1.is_empty() {
        tokio::time::sleep(Duration::from_millis(120)).await;
    }
    Ok(())
}
