use super::tab_park::{list_with_parked, park_background_tabs, unpark_tab};
use serde_json::{json, Value};

pub(super) async fn handle_tabs(
    cdp: &doghot_cdp::CdpClient,
    browser: &crate::service::browser::BrowserHandle,
    guard: &std::sync::Arc<crate::guard::Guard>,
    args: &Value,
) -> Result<String, String> {
    let result = cdp
        .call(None, "Target.getTargets", json!({}))
        .await
        .map_err(|e| e.to_string())?;
    let targets = result["targetInfos"]
        .as_array()
        .ok_or("invalid target list")?;
    let op = args["operation"].as_str().unwrap_or("list");
    match op {
        "new" => {
            let url = args["url"].as_str().unwrap_or("about:blank");
            guard.net.check_url_resolved(url).await?;
            let created = cdp
                .call(None, "Target.createTarget", json!({"url": url}))
                .await
                .map_err(|e| e.to_string())?;
            let target_id = created["targetId"]
                .as_str()
                .ok_or("createTarget returned no targetId")?
                .to_owned();
            let att = cdp
                .call(
                    None,
                    "Target.attachToTarget",
                    json!({"targetId": target_id, "flatten": true}),
                )
                .await
                .map_err(|e| e.to_string())?;
            if let Some(session) = att["sessionId"].as_str() {
                enable_dialog_events(cdp, session).await;
                let _ = cdp
                    .call(
                        None,
                        "Target.activateTarget",
                        json!({"targetId": target_id}),
                    )
                    .await;
                let old_session = {
                    let mut live = browser.write().await;
                    let old = (live.target_id != target_id && !live.session.is_empty())
                        .then(|| live.session.clone());
                    live.session = session.to_owned();
                    live.target_id = target_id.clone();
                    old
                };
                if let Some(sid) = old_session {
                    let _ = cdp
                        .call(None, "Target.detachFromTarget", json!({"sessionId": sid}))
                        .await;
                }
            }
            park_background_tabs(cdp, browser, &target_id).await;
            Ok(format!("opened tab {target_id} ({url})"))
        }
        "activate" | "close" => {
            let index = args["id"].as_u64().ok_or("tab id is required")? as usize;
            let live_pages: Vec<&Value> = targets
                .iter()
                .filter(|item| item["type"] == "page")
                .collect();
            if index >= live_pages.len() {
                let parked_idx = index - live_pages.len();
                return if op == "activate" {
                    unpark_tab(cdp, browser, parked_idx).await
                } else {
                    let mut live = browser.write().await;
                    if parked_idx >= live.parked.len() {
                        return Err("tab not found".into());
                    }
                    live.parked.remove(parked_idx);
                    Ok(format!("tabs close #{index} (parked)"))
                };
            }
            // Chromium exits with its last tab.
            if op == "close" && live_pages.len() == 1 {
                return Err("cannot close the last tab; navigate to about:blank instead".into());
            }
            let target = live_pages[index]["targetId"]
                .as_str()
                .ok_or("tab not found")?;
            let method = if op == "activate" {
                "Target.activateTarget"
            } else {
                "Target.closeTarget"
            };
            cdp.call(None, method, json!({"targetId": target}))
                .await
                .map_err(|e| e.to_string())?;
            if op == "activate" {
                attach_target(cdp, browser, target).await;
                park_background_tabs(cdp, browser, target).await;
            } else {
                reattach_if_closed(cdp, browser, target).await;
            }
            Ok(format!("tabs {op} #{index}"))
        }
        "list" => {
            let parked = browser.read().await.parked.clone();
            Ok(list_with_parked(&result, &parked).to_string())
        }
        _ => Err("tabs operation must be list, new, activate or close".into()),
    }
}

/// A tab that already shows a dialog may never answer, so do not wait long.
async fn enable_dialog_events(cdp: &doghot_cdp::CdpClient, session: &str) {
    let enable = cdp.call(Some(session), "Page.enable", json!({}));
    let _ = tokio::time::timeout(std::time::Duration::from_secs(3), enable).await;
}

/// Who opened the tab we are attached to, as `(tab, opener)`.
static OPENER: std::sync::Mutex<Option<(String, String)>> = std::sync::Mutex::new(None);

/// The tab to fall back to when `gone` closed: its opener, else the first page.
fn next_page(infos: &[Value], gone: &str) -> Option<String> {
    let opener = OPENER
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .filter(|(tab, _)| tab == gone)
        .map(|(_, opener)| opener);
    let pages = || infos.iter().filter(|i| i["type"] == "page");
    pages()
        .find(|i| i["targetId"].as_str() == opener.as_deref())
        .or_else(|| pages().next())
        .and_then(|i| i["targetId"].as_str())
        .map(str::to_owned)
}

async fn remember_opener(cdp: &doghot_cdp::CdpClient, target_id: &str) {
    let Ok(list) = cdp.call(None, "Target.getTargets", json!({})).await else {
        return;
    };
    let opener = list["targetInfos"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|t| t["targetId"] == target_id)
        .and_then(|t| t["openerId"].as_str())
        .map(|opener| (target_id.to_owned(), opener.to_owned()));
    *OPENER.lock().unwrap_or_else(|e| e.into_inner()) = opener;
}

/// If the active target died on its own (a popup calling `window.close`), attach
/// to another page target so actions do not run against a dead session.
pub(super) async fn ensure_active_target(
    cdp: &doghot_cdp::CdpClient,
    browser: &crate::service::browser::BrowserHandle,
) -> Result<(), String> {
    let target_id = browser.read().await.target_id.clone();
    let targets = cdp
        .call(None, "Target.getTargets", json!({}))
        .await
        .map_err(|e| e.to_string())?;
    let infos = targets["targetInfos"]
        .as_array()
        .ok_or("invalid target list")?;
    if infos.iter().any(|i| i["targetId"] == target_id.as_str()) {
        return Ok(());
    }
    let next = match next_page(infos, &target_id) {
        Some(id) => id,
        None => cdp
            .call(None, "Target.createTarget", json!({"url": "about:blank"}))
            .await
            .map_err(|e| e.to_string())?["targetId"]
            .as_str()
            .ok_or("createTarget returned no targetId")?
            .to_owned(),
    };
    let next = next.as_str();
    attach_target(cdp, browser, next).await;
    let _ = cdp
        .call(None, "Target.activateTarget", json!({"targetId": next}))
        .await;
    if browser.read().await.target_id != next {
        return Err(format!("could not reattach to tab {next}"));
    }
    Ok(())
}

async fn reattach_if_closed(
    cdp: &doghot_cdp::CdpClient,
    browser: &crate::service::browser::BrowserHandle,
    closed_target: &str,
) {
    if browser.read().await.target_id != closed_target {
        return;
    }
    let Ok(next) = cdp.call(None, "Target.getTargets", json!({})).await else {
        return;
    };
    let Some(new_target) = next["targetInfos"]
        .as_array()
        .and_then(|items| {
            items
                .iter()
                .find(|i| i["type"] == "page" && i["targetId"] != closed_target)
        })
        .and_then(|i| i["targetId"].as_str())
        .map(str::to_owned)
    else {
        return;
    };
    attach_target(cdp, browser, &new_target).await;
}

async fn attach_target(
    cdp: &doghot_cdp::CdpClient,
    browser: &crate::service::browser::BrowserHandle,
    target_id: &str,
) {
    if let Ok(att) = cdp
        .call(
            None,
            "Target.attachToTarget",
            json!({"targetId": target_id, "flatten": true}),
        )
        .await
    {
        if let Some(session) = att["sessionId"].as_str() {
            // Dialog events only arrive from sessions with the Page domain on.
            enable_dialog_events(cdp, session).await;
            remember_opener(cdp, target_id).await;
            let old_session = {
                let mut live = browser.write().await;
                let old = (live.target_id != target_id && !live.session.is_empty())
                    .then(|| live.session.clone());
                live.session = session.to_owned();
                live.target_id = target_id.to_owned();
                old
            };
            if let Some(sid) = old_session {
                let _ = cdp
                    .call(None, "Target.detachFromTarget", json!({"sessionId": sid}))
                    .await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{next_page, OPENER};
    use serde_json::json;

    #[test]
    fn a_closed_popup_returns_to_its_opener() {
        let infos = [
            json!({"type": "page", "targetId": "other"}),
            json!({"type": "page", "targetId": "opener"}),
        ];
        *OPENER.lock().unwrap() = Some(("popup".into(), "opener".into()));
        assert_eq!(next_page(&infos, "popup").as_deref(), Some("opener"));
        assert_eq!(next_page(&infos, "unrelated").as_deref(), Some("other"));
    }
}
