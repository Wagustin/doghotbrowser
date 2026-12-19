use super::{
    target::{lookup_element, next_seed, parse_id, parse_xy},
    view::ViewCache,
};
use crate::service::CdpAdapter;
use doghot_human::{
    mouse_path_with_pace, scroll_plan, typing_plan, typing_plan_with_pace, Pace, Point,
};
use serde_json::Value;
use std::{sync::Arc, time::Duration};

pub(super) async fn resolve_target(
    target: &str,
    cdp: &doghot_cdp::CdpClient,
    session: &str,
    cache: &ViewCache,
) -> Result<(i32, i32, String), String> {
    if let Some((x, y)) = parse_xy(target)? {
        return Ok((x, y, format!("({x},{y})")));
    }
    let id = parse_id(target)?;
    if let Some(view) = cache.get().await {
        if let Some(found) = lookup_element(&view, id) {
            return Ok(found);
        }
    }
    let adapter = CdpAdapter(cdp.clone(), session.to_owned());
    let view = doghot_view::capture(&adapter, None, cache.next_id())
        .await
        .map_err(|e| e.to_string())?;
    cache.store(view.clone()).await;
    lookup_element(&view, id).ok_or_else(|| "element not found in current view".into())
}

pub(super) async fn move_pointer(
    display: &Arc<doghot_x11::input::Display>,
    x: i32,
    y: i32,
    pace: Pace,
) {
    let (sx, sy) = display.pointer();
    let path = mouse_path_with_pace(
        Point {
            x: sx as f32,
            y: sy as f32,
        },
        Point {
            x: x as f32,
            y: y as f32,
        },
        24.0,
        next_seed(),
        pace,
    );
    let mut prev_t = 0_u32;
    for p in path {
        let dt = p.t_ms.saturating_sub(prev_t);
        prev_t = p.t_ms;
        if dt > 0 {
            tokio::time::sleep(Duration::from_millis(dt as u64)).await;
        }
        display.move_to(p.x as i32, p.y as i32);
    }
}

pub(super) async fn click_or_drag(
    cdp: &doghot_cdp::CdpClient,
    session: &str,
    display: &Arc<doghot_x11::input::Display>,
    cache: &ViewCache,
    pace: Pace,
    name: &str,
    args: &Value,
) -> Result<String, String> {
    let key = if name == "drag" { "from" } else { "target" };
    let target = args[key]
        .as_str()
        .ok_or("target must be a view id or x,y")?;
    let (x, y, label) = resolve_target(target, cdp, session, cache).await?;
    move_pointer(display, x, y, pace).await;
    if name == "move" {
        return Ok(format!("moved to {label} at ({x},{y})"));
    }
    display.focus_under_pointer();
    if name == "click" {
        let button = if args["button"] == "right" { 3 } else { 1 };
        let count = args["count"].as_u64().unwrap_or(1).clamp(1, 3);
        let hold = Duration::from_millis(pace.click_hold_ms());
        for index in 0..count {
            if index > 0 {
                tokio::time::sleep(hold).await;
            }
            display.button(button, true);
            tokio::time::sleep(hold).await;
            display.button(button, false);
        }
        Ok(format!("clicked {label} at ({x},{y})"))
    } else {
        let to = args["to"].as_str().ok_or("to is required")?;
        let (tx, ty, _) = resolve_target(to, cdp, session, cache).await?;
        display.button(1, true);
        move_pointer(display, tx, ty, pace).await;
        display.button(1, false);
        Ok(format!("dragged ({x},{y}) -> ({tx},{ty})"))
    }
}

pub(super) async fn scroll_and_type(
    display: &Arc<doghot_x11::input::Display>,
    pace: Pace,
    name: &str,
    args: &Value,
) -> Result<String, String> {
    if name == "scroll" {
        let dx = args["dx"].as_i64().unwrap_or(0) as i32;
        let dy = args["dy"].as_i64().unwrap_or(0) as i32;
        for step in scroll_plan(dy, next_seed()) {
            display.scroll(dx, step.delta);
            tokio::time::sleep(Duration::from_millis(step.delay_ms as u64)).await;
        }
        let (px, py) = display.pointer();
        return Ok(format!("scrolled {dx},{dy} at ({px},{py})"));
    }
    let text = args["text"].as_str().ok_or("text is required")?;
    let count = type_text(display, text, pace, args["wpm"].as_u64().map(|w| w as u32)).await?;
    let (px, py) = display.pointer();
    Ok(format!("typed {count} chars | pointer=({px},{py})"))
}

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
    let mut prev_up = 0_u32;
    for ev in &plan {
        let wait_ms = ev.down_ms.saturating_sub(prev_up);
        if wait_ms > 0 {
            tokio::time::sleep(Duration::from_millis(wait_ms as u64)).await;
        }
        let sym = doghot_x11::keys::keysym_for_char(ev.ch);
        display
            .key(sym, true)
            .map_err(|e| format!("cannot type U+{:04X}: {e:?}", ev.ch as u32))?;
        tokio::time::sleep(Duration::from_millis(ev.hold_ms as u64)).await;
        display
            .key(sym, false)
            .map_err(|e| format!("cannot type U+{:04X}: {e:?}", ev.ch as u32))?;
        prev_up = ev.down_ms.saturating_add(ev.hold_ms);
    }
    Ok(plan.len())
}
