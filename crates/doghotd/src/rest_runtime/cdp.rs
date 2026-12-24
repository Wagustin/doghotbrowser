use doghot_cdp::CdpClient;
use doghot_rest::{Proposal, TabInfo};
use serde_json::{json, Value};

pub(super) async fn discard(cdp: &CdpClient, target_id: &str) -> Result<(), String> {
    cdp.call(None, "Target.closeTarget", json!({"targetId": target_id}))
        .await
        .map(|_| ())
        .map_err(|error| error.to_string())
}

pub(super) struct RestCdp {
    pub(super) cdp: CdpClient,
}

impl crate::rest::CdpDiscard for RestCdp {
    type Error = String;

    async fn freeze(&mut self, target_id: &str) -> Result<(), Self::Error> {
        let attached = self
            .cdp
            .call(
                None,
                "Target.attachToTarget",
                json!({"targetId": target_id, "flatten": true}),
            )
            .await
            .map_err(|e| e.to_string())?;
        let session = attached["sessionId"]
            .as_str()
            .ok_or("missing CDP session")?
            .to_owned();
        let freeze_res = self
            .cdp
            .call(
                Some(&session),
                "Page.setWebLifecycleState",
                json!({"state": "frozen"}),
            )
            .await
            .map(|_| ())
            .map_err(|e| e.to_string());
        // Always detach so we never leak CDP sessions or keep tabs flagged active.
        let _ = self
            .cdp
            .call(
                None,
                "Target.detachFromTarget",
                json!({"sessionId": session}),
            )
            .await;
        freeze_res
    }

    async fn discard(&mut self, target_id: &str) -> Result<(), Self::Error> {
        let result = discard(&self.cdp, target_id).await;
        crate::rest::proposals::remove_target(target_id);
        result
    }

    async fn proposal(&mut self, proposal: Proposal) -> Result<(), Self::Error> {
        crate::rest::proposals::add(proposal);
        Ok(())
    }
}

pub(super) fn build_tabs(
    targets: &Value,
    renderer_mb: u64,
    human_control: bool,
    active: &str,
) -> Vec<TabInfo> {
    let pages: Vec<&Value> = targets["targetInfos"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| item["type"] == "page")
        .collect();
    // Only the total is measured, so share it out; the whole sum on every tab
    // would make them all look too heavy.
    let each_mb = renderer_mb / pages.len().max(1) as u64;
    pages
        .into_iter()
        .enumerate()
        .map(|(index, item)| TabInfo {
            id: index as u32,
            target_id: item["targetId"].as_str().unwrap_or_default().to_owned(),
            active: item["targetId"].as_str() == Some(active),
            human_control,
            memory_mb: each_mb,
            ..Default::default()
        })
        .collect()
}

pub fn pending() -> Vec<Proposal> {
    crate::rest::proposals::list()
}

pub fn pending_json() -> Vec<Value> {
    pending()
        .into_iter()
        .map(|p| {
            json!({
                "id": p.id, "tab": p.tab, "target_id": p.target_id,
                "expires_at_ms": p.expires_at_ms, "reason": p.reason
            })
        })
        .collect()
}

pub async fn answer(cdp: &CdpClient, id: &str, decision: &str) -> Result<String, String> {
    let proposal = pending()
        .into_iter()
        .find(|item| item.id == id)
        .ok_or("proposal not found or expired")?;
    match decision {
        "keep" => {}
        "close" => discard(cdp, &proposal.target_id).await?,
        _ => return Err("answer must be keep or close".into()),
    }
    crate::rest::proposals::remove_id(id);
    Ok(format!("proposal {id}: {decision}"))
}

#[cfg(test)]
mod tests {
    use super::build_tabs;
    use serde_json::json;

    #[test]
    fn memory_is_shared_and_the_attached_tab_is_the_active_one() {
        let targets = json!({"targetInfos": [
            {"type": "page", "targetId": "a"},
            {"type": "service_worker", "targetId": "w"},
            {"type": "page", "targetId": "b"},
        ]});
        let tabs = build_tabs(&targets, 900, false, "b");
        assert_eq!(tabs.len(), 2);
        assert!(!tabs[0].active && tabs[1].active);
        assert_eq!(tabs[0].memory_mb, 450);
    }
}
