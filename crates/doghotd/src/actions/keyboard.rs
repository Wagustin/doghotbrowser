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
    let mut timeline: Vec<(u32, char, u32, bool)> = Vec::with_capacity(plan.len() * 2);
    for ev in &plan {
        let sym = doghot_x11::keys::keysym_for_char(ev.ch);
        timeline.push((ev.down_ms, ev.ch, sym, true));
        timeline.push((ev.down_ms.saturating_add(ev.hold_ms), ev.ch, sym, false));
    }
    // Sort by time; if a release and press share the exact tick, emit release first.
    timeline.sort_by_key(|&(t, _, _, down)| (t, down));
    let start = tokio::time::Instant::now();
    for (t_ms, ch, sym, down) in timeline {
        let target = start + Duration::from_millis(t_ms as u64);
        if tokio::time::Instant::now() < target {
            tokio::time::sleep_until(target).await;
        }
        display
            .key(sym, down)
            .map_err(|e| format!("cannot type U+{:04X}: {e:?}", ch as u32))?;
    }
    Ok(plan.len())
}
