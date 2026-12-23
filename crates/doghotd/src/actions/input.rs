pub(super) use super::keyboard::{clear_focused, type_text};
use super::{
    target::{lookup_element, next_seed, parse_id, parse_xy},
    view::ViewCache,
};
use doghot_human::{mouse_path_with_pace, scroll_plan_with_pace, Pace, Point};
use serde_json::Value;
use std::{sync::Arc, time::Duration};
pub(super) async fn resolve_target(
    target: &str,
    cdp: &doghot_cdp::CdpClient,
    session: &str,
    cache: &ViewCache,
) -> Result<(i32, i32, f32, String), String> {
    if let Some((x, y)) = parse_xy(target)? {
        return Ok((x, y, 24.0, format!("({x},{y})")));
    }
    let id = parse_id(target)?;
    if let Some(view) = cache.get().await {
        if let Some(found) = lookup_element(&view, id) {
            return Ok(found);
        }
    }
    let view = cache.capture(cdp, session).await?;
    cache.store(view.clone()).await;
    lookup_element(&view, id).ok_or_else(|| "element not found in current view".into())
}
pub(super) async fn move_pointer(
    display: &Arc<doghot_x11::input::Display>,
    x: i32,
    y: i32,
    target_w: f32,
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
        target_w.max(8.0),
        next_seed(),
        pace,
    );
    let start = tokio::time::Instant::now();
    for p in path {
        let target = start + Duration::from_millis(p.t_ms as u64);
        if tokio::time::Instant::now() < target {
            tokio::time::sleep_until(target).await;
        }
        display.move_to(p.x as i32, p.y as i32);
    }
}
pub(super) async fn click_or_drag(
    ctx: &super::ActionCtx<'_>,
    name: &str,
    args: &Value,
) -> Result<String, String> {
    let (cdp, session, display, cache, guard, pace) = (
        ctx.cdp,
        ctx.session,
        ctx.display,
        ctx.cache,
        ctx.guard,
        ctx.pace,
    );
    let origin = active_origin(cdp, ctx.browser).await;
    let key = if name == "drag" { "from" } else { "target" };
    let target = args[key]
        .as_str()
        .ok_or("target must be a view id or x,y")?;
    let (x, y, target_w, mut label) = resolve_target(target, cdp, session, cache).await?;
    if parse_xy(target)?.is_some() {
        if above_page(cdp, session, x, y).await {
            return Err("target is outside the web page (browser toolbar)".into());
        }
        label = node_label(cdp, session, x, y).await.unwrap_or(label);
    }
    if matches!(name, "click" | "drag") && guard.approvals.needs_click_approval(&origin, &label) {
        let before = node_label(cdp, session, x, y).await;
        guard.approvals.request("click", &origin, &label).await?;
        // The page may navigate or re-render while the human decides.
        if active_origin(cdp, ctx.browser).await != origin
            || node_label(cdp, session, x, y).await != before
        {
            return Err("page changed while approval was pending; nothing was clicked".into());
        }
    }
    move_pointer(display, x, y, target_w, pace).await;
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
        let (tx, ty, tw, _) = resolve_target(to, cdp, session, cache).await?;
        let grab_ms = args["hold_ms"].as_u64().unwrap_or(45).min(1000);
        display.button(1, true);
        tokio::time::sleep(Duration::from_millis(grab_ms)).await;
        move_pointer(display, tx, ty, tw, pace).await;
        tokio::time::sleep(Duration::from_millis(30)).await;
        display.button(1, false);
        Ok(format!("dragged ({x},{y}) -> ({tx},{ty})"))
    }
}
async fn active_origin(
    cdp: &doghot_cdp::CdpClient,
    browser: &crate::service::browser::BrowserHandle,
) -> String {
    let target_id = browser.read().await.target_id.clone();
    cdp.call(None, "Target.getTargets", serde_json::json!({}))
        .await
        .ok()
        .and_then(|targets| {
            targets["targetInfos"]
                .as_array()?
                .iter()
                .find(|target| target["targetId"] == target_id)?
                .get("url")?
                .as_str()
                .map(str::to_owned)
        })
        .and_then(|url| crate::vault::canonical_origin(&url))
        .unwrap_or_else(|| "unknown".into())
}
/// Raw coordinates above the viewport would operate the address bar.
async fn above_page(cdp: &doghot_cdp::CdpClient, session: &str, x: i32, y: i32) -> bool {
    let empty = serde_json::json!({});
    let (Ok(window), Ok(metrics)) = (
        cdp.call(Some(session), "Browser.getWindowForTarget", empty.clone())
            .await,
        cdp.call(Some(session), "Page.getLayoutMetrics", empty)
            .await,
    ) else {
        return false;
    };
    doghot_view::screen_to_css(&window, &metrics, x, y).1 < 0
}
/// Address bar, new tab or window, closing and developer tools shortcuts.
pub(super) fn reaches_browser_ui(symbols: &[u32]) -> bool {
    let has = |wanted: &[u32]| symbols.iter().any(|s| wanted.contains(s));
    let ctrl = has(&[0xffe3, 0xffe4]);
    let alt = has(&[0xffe9, 0xffea]);
    let shift = has(&[0xffe1, 0xffe2]);
    let letter = |set: &str| {
        symbols
            .iter()
            .any(|&s| char::from_u32(s).is_some_and(|c| set.contains(c.to_ascii_lowercase())))
    };
    // F6 focuses the address bar and F12 opens developer tools.
    has(&[0xffc3, 0xffc9])
        || ((ctrl || alt) && has(&[0xffc1]))
        || (alt && letter("d"))
        || (ctrl && letter("ltnwq"))
        || (ctrl && shift && letter("ijc"))
}
/// Describes the DOM node under a screen point. CDP takes viewport CSS pixels, not screen pixels.
pub(super) async fn hit_node(
    cdp: &doghot_cdp::CdpClient,
    session: &str,
    x: i32,
    y: i32,
) -> Option<(i64, String, Value)> {
    let empty = serde_json::json!({});
    let window = cdp
        .call(Some(session), "Browser.getWindowForTarget", empty.clone())
        .await
        .ok()?;
    let metrics = cdp
        .call(Some(session), "Page.getLayoutMetrics", empty)
        .await
        .ok()?;
    let (cx, cy) = doghot_view::screen_to_css(&window, &metrics, x, y);
    let params = serde_json::json!({"x":cx,"y":cy,"includeUserAgentShadowDOM":false});
    let hit = cdp
        .call(Some(session), "DOM.getNodeForLocation", params)
        .await
        .ok()?;
    let backend = hit["backendNodeId"].as_i64()?;
    let mut node = cdp
        .call(
            Some(session),
            "DOM.describeNode",
            serde_json::json!({"backendNodeId":backend}),
        )
        .await
        .ok()?;
    let frame = hit["frameId"].as_str().unwrap_or("").to_owned();
    Some((backend, frame, node["node"].take()))
}
async fn node_label(cdp: &doghot_cdp::CdpClient, session: &str, x: i32, y: i32) -> Option<String> {
    let (backend, _, node) = hit_node(cdp, session, x, y).await?;
    let tag = node["nodeName"].as_str()?.to_ascii_lowercase();
    // The accessible name is what approval rules match on; the tag alone never does.
    let name = cdp
        .call(
            Some(session),
            "Accessibility.getPartialAXTree",
            serde_json::json!({"backendNodeId": backend, "fetchRelatives": false}),
        )
        .await
        .ok()
        .and_then(|tree| {
            tree["nodes"][0]["name"]["value"]
                .as_str()
                .map(str::to_owned)
        })
        .unwrap_or_default();
    Some(format!("{tag} {name:?}"))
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
        let start = tokio::time::Instant::now();
        let mut elapsed = 0_u64;
        for step in scroll_plan_with_pace(dy, next_seed(), pace) {
            display.scroll(dx, step.delta);
            elapsed += step.delay_ms as u64;
            let target = start + Duration::from_millis(elapsed);
            if tokio::time::Instant::now() < target {
                tokio::time::sleep_until(target).await;
            }
        }
        let (px, py) = display.pointer();
        return Ok(format!("scrolled {dx},{dy} at ({px},{py})"));
    }
    let text = args["text"].as_str().ok_or("text is required")?;
    if args["clear"].as_bool().unwrap_or(false) {
        clear_focused(display, pace).await?;
    }
    let count = type_text(display, text, pace, args["wpm"].as_u64().map(|w| w as u32)).await?;
    let (px, py) = display.pointer();
    Ok(format!("typed {count} chars | pointer=({px},{py})"))
}
/// Return, keypad Enter and Space activate the focused control; Ctrl, Alt and
/// Meta combinations reach access keys.
pub(super) fn combo_activates(symbols: &[u32]) -> bool {
    symbols.iter().any(|&s| {
        matches!(
            s,
            0xff0d | 0xff8d | 0x20 | 0xffe3 | 0xffe4 | 0xffe9 | 0xffea | 0xffeb | 0xffec
        )
    })
}

pub(super) async fn approve_activation(
    cdp: &doghot_cdp::CdpClient,
    browser: &crate::service::browser::BrowserHandle,
    guard: &Arc<crate::guard::Guard>,
    action: &str,
    detail: &str,
) -> Result<(), String> {
    let origin = active_origin(cdp, browser).await;
    if !guard.approvals.needs_click_approval(&origin, detail) {
        return Ok(());
    }
    guard.approvals.request(action, &origin, detail).await?;
    if active_origin(cdp, browser).await != origin {
        return Err("page changed while approval was pending; nothing was sent".into());
    }
    Ok(())
}

#[cfg(test)]
mod activation_tests {
    use super::combo_activates;

    #[test]
    fn browser_ui_shortcuts_are_recognised() {
        let reaches =
            |combo| super::reaches_browser_ui(&doghot_x11::keys::parse_combo(combo).unwrap());
        for combo in [
            "ctrl+l",
            "alt+d",
            "ctrl+t",
            "ctrl+w",
            "ctrl+shift+j",
            "F12",
            "F6",
            "ctrl+F4",
        ] {
            assert!(reaches(combo), "{combo}");
        }
        for combo in [
            "ctrl+a",
            "ctrl+c",
            "ctrl+u",
            "F4",
            "ctrl+k",
            "ctrl+Return",
            "alt+Left",
            "Tab",
        ] {
            assert!(!reaches(combo), "{combo}");
        }
    }

    #[test]
    fn activating_combos_are_recognised() {
        let parse = |c| doghot_x11::keys::parse_combo(c).unwrap();
        for combo in ["space", "alt+p", "Return", "ctrl+Return"] {
            assert!(combo_activates(&parse(combo)), "{combo}");
        }
        for combo in ["Tab", "Down"] {
            assert!(!combo_activates(&parse(combo)), "{combo}");
        }
    }
}
