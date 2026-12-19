use doghot_human::Pace;
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};

mod input;
mod secrets;
mod target;
pub mod view;

pub use view::ViewCache;

pub enum ActionOutput {
    Text(String),
    Image {
        data_b64: String,
        mime_type: String,
        summary: String,
    },
}

pub struct ActionCtx<'a> {
    pub cdp: &'a doghot_cdp::CdpClient,
    pub session: &'a str,
    pub display: &'a Arc<doghot_x11::input::Display>,
    pub cache: &'a ViewCache,
    pub pace: Pace,
    pub vault: &'a Arc<crate::vault::Vault>,
}

pub async fn run(ctx: &ActionCtx<'_>, name: &str, args: &Value) -> Result<ActionOutput, String> {
    let (cdp, session, display, pace) = (ctx.cdp, ctx.session, ctx.display, ctx.pace);
    match name {
        "view" => view::handle_view(cdp, session, display, ctx.cache, args).await,
        "navigate" => {
            let url = args["url"].as_str().ok_or("url is required")?;
            cdp.call(Some(session), "Page.navigate", json!({"url": url}))
                .await
                .map_err(|e| e.to_string())?;
            let _ = cdp
                .call(Some(session), "Page.bringToFront", json!({}))
                .await;
            if display.pointer().1 < 100 {
                display.move_to(640, 450);
            }
            display.focus_under_pointer();
            let (px, py) = display.pointer();
            Ok(ActionOutput::Text(format!(
                "navigated {url} | pointer=({px},{py})"
            )))
        }
        "tabs" => handle_tabs(cdp, args).await.map(ActionOutput::Text),
        "wait" => {
            let ms = args["ms"].as_u64().unwrap_or(500).min(30_000);
            tokio::time::sleep(Duration::from_millis(ms)).await;
            Ok(ActionOutput::Text(format!("waited {ms}ms")))
        }
        "move" | "click" | "drag" => {
            input::click_or_drag(cdp, session, display, ctx.cache, pace, name, args)
                .await
                .map(ActionOutput::Text)
        }
        "scroll" | "type" => input::scroll_and_type(display, pace, name, args)
            .await
            .map(ActionOutput::Text),
        "key" => {
            let combo = args["combo"].as_str().ok_or("combo is required")?;
            let symbols = doghot_x11::keys::parse_combo(combo)?;
            let hold = Duration::from_millis(pace.key_hold_ms());
            for symbol in &symbols {
                display.key(*symbol, true).map_err(|e| format!("{e:?}"))?;
                tokio::time::sleep(hold).await;
            }
            for symbol in symbols.iter().rev() {
                display.key(*symbol, false).map_err(|e| format!("{e:?}"))?;
                tokio::time::sleep(hold).await;
            }
            let (px, py) = display.pointer();
            Ok(ActionOutput::Text(format!(
                "key {combo} | pointer=({px},{py})"
            )))
        }
        "rest" => handle_rest(cdp, args).await.map(ActionOutput::Text),
        "secrets" => secrets::handle_secrets(cdp, display, ctx.vault, args)
            .await
            .map(ActionOutput::Text),
        _ => Err("unknown tool".into()),
    }
}

async fn handle_tabs(cdp: &doghot_cdp::CdpClient, args: &Value) -> Result<String, String> {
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
            cdp.call(None, method, json!({"targetId": target}))
                .await
                .map_err(|e| e.to_string())?;
            Ok(format!(
                "tabs {} #{index}",
                args["operation"].as_str().unwrap_or("")
            ))
        }
        "list" => Ok(result.to_string()),
        _ => Err("tabs operation must be list, activate or close".into()),
    }
}

async fn handle_rest(cdp: &doghot_cdp::CdpClient, args: &Value) -> Result<String, String> {
    match args["operation"].as_str().unwrap_or("status") {
        "status" => Ok(serde_json::to_string(&crate::rest_runtime::pending_json())
            .unwrap_or_else(|_| "[]".into())),
        "answer" => {
            crate::rest_runtime::answer(
                cdp,
                args["id"].as_str().ok_or("proposal id is required")?,
                args["answer"].as_str().ok_or("answer is required")?,
            )
            .await
        }
        _ => Err("rest operation must be status or answer".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::target::{parse_id, parse_xy};

    #[test]
    fn parses_xy_and_element_id_targets() {
        assert_eq!(parse_xy("120, 340").unwrap(), Some((120, 340)));
        assert_eq!(parse_xy("#12").unwrap(), None);
        assert_eq!(parse_id("#12").unwrap(), 12);
        assert_eq!(parse_id("7").unwrap(), 7);
        assert!(parse_id("not-an-id").is_err());
        assert!(parse_xy("bad,10").is_err());
    }
}
