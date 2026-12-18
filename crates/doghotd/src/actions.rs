use crate::service::CdpAdapter;
use doghot_proto::View;
use serde_json::{json, Value};
use std::sync::Arc;
pub async fn run(
    cdp: &doghot_cdp::CdpClient,
    session: &str,
    display: &Arc<doghot_x11::input::Display>,
    name: &str,
    args: &Value,
) -> Result<String, String> {
    let adapter = CdpAdapter(cdp.clone(), session.to_owned());
    match name {
        "view" => {
            return doghot_view::capture(&adapter, None, 1)
                .await
                .map(|mut v| {
                    v.state = match crate::rest_runtime::state() {
                        "light" => doghot_proto::RestState::Light,
                        "deep" => doghot_proto::RestState::Deep,
                        _ => doghot_proto::RestState::Active,
                    };
                    v.to_lines()
                })
                .map_err(|e| e.to_string())
        }
        "navigate" => {
            let url = args["url"].as_str().ok_or("url is required")?;
            cdp.call(Some(session), "Page.navigate", json!({"url":url}))
                .await
                .map_err(|e| e.to_string())?;
            // Give keyboard focus to the page content, not the address bar.
            let _ = cdp
                .call(Some(session), "Page.bringToFront", json!({}))
                .await;
        }
        "tabs" => {
            let result = cdp
                .call(None, "Target.getTargets", json!({}))
                .await
                .map_err(|e| e.to_string())?;
            let targets = result["targetInfos"]
                .as_array()
                .ok_or("invalid target list")?;
            match args["operation"].as_str().unwrap_or("list") {
                "activate" | "close" => {
                    let index = args["id"].as_u64().ok_or("tab id is required")? as usize;
                    let target = targets
                        .iter()
                        .filter(|item| item["type"] == "page")
                        .nth(index)
                        .and_then(|item| item["targetId"].as_str())
                        .ok_or("tab not found")?;
                    let method = if args["operation"] == "activate" {
                        "Target.activateTarget"
                    } else {
                        "Target.closeTarget"
                    };
                    cdp.call(None, method, json!({"targetId":target}))
                        .await
                        .map_err(|e| e.to_string())?;
                }
                "list" => return Ok(result.to_string()),
                _ => return Err("tabs operation must be list, activate or close".into()),
            }
        }
        "wait" => {
            tokio::time::sleep(std::time::Duration::from_millis(
                args["ms"].as_u64().unwrap_or(500).min(30_000),
            ))
            .await
        }
        "move" | "click" | "drag" => {
            let view = doghot_view::capture(&adapter, None, 1)
                .await
                .map_err(|e| e.to_string())?;
            let target = &args[if name == "drag" { "from" } else { "target" }];
            let (x, y) = point(
                target.as_str().ok_or("target must be a view id or x,y")?,
                &view,
            )?;
            let (start_x, start_y) = display.pointer();
            let points = doghot_human::mouse_path(
                doghot_human::Point {
                    x: start_x as f32,
                    y: start_y as f32,
                },
                doghot_human::Point {
                    x: x as f32,
                    y: y as f32,
                },
                24.0,
                17,
            );
            for p in points {
                display.move_to(p.x as i32, p.y as i32);
                tokio::time::sleep(std::time::Duration::from_millis(12)).await;
            }
            if name == "click" {
                display.focus_under_pointer();
                let button = if args["button"] == "right" { 3 } else { 1 };
                let count = args["count"].as_u64().unwrap_or(1).clamp(1, 3);
                for index in 0..count {
                    if index > 0 {
                        tokio::time::sleep(std::time::Duration::from_millis(120)).await;
                    }
                    display.button(button, true);
                    tokio::time::sleep(std::time::Duration::from_millis(80)).await;
                    display.button(button, false);
                }
            } else if name == "drag" {
                display.focus_under_pointer();
                display.button(1, true);
                let (tx, ty) = point(args["to"].as_str().ok_or("to is required")?, &view)?;
                for p in doghot_human::mouse_path(
                    doghot_human::Point {
                        x: x as f32,
                        y: y as f32,
                    },
                    doghot_human::Point {
                        x: tx as f32,
                        y: ty as f32,
                    },
                    24.0,
                    29,
                ) {
                    display.move_to(p.x as i32, p.y as i32);
                    tokio::time::sleep(std::time::Duration::from_millis(12)).await;
                }
                display.button(1, false);
            }
        }
        "scroll" => {
            let delta = args["dy"].as_i64().unwrap_or(0) as i32;
            for step in doghot_human::scroll_plan(delta, 31) {
                display.scroll(args["dx"].as_i64().unwrap_or(0) as i32, step.delta);
                tokio::time::sleep(std::time::Duration::from_millis(step.delay_ms as u64)).await;
            }
        }
        "type" => {
            let text = args["text"].as_str().ok_or("text is required")?;
            // Keyboard focus follows the pointer; keep it off the browser chrome.
            if display.pointer().1 < 100 {
                display.move_to(640, 450);
            }
            display.focus_under_pointer();
            for key in
                doghot_human::typing_plan(text, args["wpm"].as_u64().unwrap_or(50) as u32, 37)
            {
                let symbol = doghot_x11::keys::keysym_for_char(key.ch);
                display
                    .key(symbol, true)
                    .map_err(|e| format!("cannot type U+{:04X}: {e:?}", key.ch as u32))?;
                tokio::time::sleep(std::time::Duration::from_millis(key.hold_ms as u64)).await;
                display
                    .key(symbol, false)
                    .map_err(|e| format!("cannot type U+{:04X}: {e:?}", key.ch as u32))?;
                tokio::time::sleep(std::time::Duration::from_millis(60)).await;
            }
        }
        "key" => {
            let symbols =
                doghot_x11::keys::parse_combo(args["combo"].as_str().ok_or("combo is required")?)?;
            for symbol in &symbols {
                display.key(*symbol, true).map_err(|e| format!("{e:?}"))?;
                tokio::time::sleep(std::time::Duration::from_millis(30)).await;
            }
            for symbol in symbols.iter().rev() {
                display.key(*symbol, false).map_err(|e| format!("{e:?}"))?;
                tokio::time::sleep(std::time::Duration::from_millis(30)).await;
            }
        }
        "rest" => {
            let operation = args["operation"].as_str().unwrap_or("status");
            if operation == "status" {
                return Ok(serde_json::to_string(&crate::rest_runtime::pending_json())
                    .unwrap_or_else(|_| "[]".into()));
            }
            if operation == "answer" {
                return crate::rest_runtime::answer(
                    cdp,
                    args["id"].as_str().ok_or("proposal id is required")?,
                    args["answer"].as_str().ok_or("answer is required")?,
                )
                .await;
            }
            return Err("rest operation must be status or answer".into());
        }
        _ => return Err("unknown tool".into()),
    }
    doghot_view::capture(&adapter, None, 1)
        .await
        .map(|v| v.to_lines())
        .map_err(|e| e.to_string())
}
fn point(target: &str, view: &View) -> Result<(i32, i32), String> {
    if let Some((x, y)) = target.split_once(',') {
        return Ok((
            x.trim().parse().map_err(|_| "invalid x coordinate")?,
            y.trim().parse().map_err(|_| "invalid y coordinate")?,
        ));
    }
    let id = target
        .trim_start_matches('#')
        .parse::<u32>()
        .map_err(|_| "target must be #id or x,y")?;
    let rect = &view
        .elements
        .iter()
        .find(|e| e.id == id)
        .ok_or("element not found in current view")?
        .rect;
    Ok((
        rect.x + rect.width as i32 / 2,
        rect.y + rect.height as i32 / 2,
    ))
}
