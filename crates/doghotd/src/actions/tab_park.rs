use crate::service::browser::{BrowserHandle, ParkedTab};
use serde_json::{json, Value};

const MAX_PARKED: usize = 32;

pub(super) async fn park_background_tabs(
    cdp: &doghot_cdp::CdpClient,
    browser: &BrowserHandle,
    active_id: &str,
) {
    let Ok(list) = cdp.call(None, "Target.getTargets", json!({})).await else {
        return;
    };
    let bg: Vec<(String, String, String)> = list["targetInfos"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|i| i["type"] == "page")
        .filter_map(|i| {
            let id = i["targetId"].as_str()?;
            if id == active_id {
                return None;
            }
            Some((
                id.to_owned(),
                i["title"].as_str().unwrap_or("").to_owned(),
                i["url"].as_str().unwrap_or("").to_owned(),
            ))
        })
        .collect();
    if bg.is_empty() {
        return;
    }
    let mut parked_any = false;
    for (id, title, url) in bg {
        if should_park_url(&url) {
            let mut live = browser.write().await;
            if !live.parked.iter().any(|p| p.url == url) {
                if live.parked.len() >= MAX_PARKED {
                    live.parked.remove(0);
                }
                live.parked.push(ParkedTab { title, url });
            }
        }
        let _ = cdp
            .call(None, "Target.closeTarget", json!({"targetId": id}))
            .await;
        parked_any = true;
    }
    if parked_any {
        let _ = cdp
            .call(
                None,
                "Memory.simulatePressureNotification",
                json!({"level": "critical"}),
            )
            .await;
    }
}

pub(super) async fn unpark_tab(
    cdp: &doghot_cdp::CdpClient,
    browser: &BrowserHandle,
    parked_idx: usize,
) -> Result<String, String> {
    let tab = {
        let mut live = browser.write().await;
        if parked_idx >= live.parked.len() {
            return Err("tab not found".into());
        }
        live.parked.remove(parked_idx)
    };
    let created = cdp
        .call(None, "Target.createTarget", json!({"url": tab.url}))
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
    Ok(format!("unparked tab ({})", tab.url))
}

pub(super) fn list_with_parked(targets: &Value, parked: &[ParkedTab]) -> Value {
    let mut out = targets.clone();
    if let Some(arr) = out["targetInfos"].as_array_mut() {
        for (i, p) in parked.iter().enumerate() {
            arr.push(json!({
                "targetId": format!("parked-{i}"),
                "type": "page",
                "title": p.title,
                "url": p.url,
                "attached": false,
                "parked": true
            }));
        }
    }
    out["parkedTabs"] = serde_json::to_value(parked).unwrap_or_else(|_| json!([]));
    out
}

fn should_park_url(url: &str) -> bool {
    !url.is_empty() && !url.starts_with("about:") && !url.starts_with("chrome://")
}
