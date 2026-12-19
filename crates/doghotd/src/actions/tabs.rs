use serde_json::{json, Value};

pub(super) async fn handle_tabs(
    cdp: &doghot_cdp::CdpClient,
    browser: &crate::service::browser::BrowserHandle,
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
        "activate" | "close" => {
            let index = args["id"].as_u64().ok_or("tab id is required")? as usize;
            let target = targets
                .iter()
                .filter(|item| item["type"] == "page")
                .nth(index)
                .and_then(|item| item["targetId"].as_str())
                .ok_or("tab not found")?;
            let method = if op == "activate" {
                "Target.activateTarget"
            } else {
                "Target.closeTarget"
            };
            cdp.call(None, method, json!({"targetId": target}))
                .await
                .map_err(|e| e.to_string())?;
            if op == "close" {
                reattach_if_closed(cdp, browser, target).await;
            }
            Ok(format!("tabs {op} #{index}"))
        }
        "list" => Ok(result.to_string()),
        _ => Err("tabs operation must be list, activate or close".into()),
    }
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
    if let Ok(att) = cdp
        .call(
            None,
            "Target.attachToTarget",
            json!({"targetId": new_target, "flatten": true}),
        )
        .await
    {
        if let Some(session) = att["sessionId"].as_str() {
            let mut live = browser.write().await;
            live.session = session.to_owned();
            live.target_id = new_target;
        }
    }
}
