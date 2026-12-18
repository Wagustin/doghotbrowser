use doghot_cdp::CdpClient;
use doghot_rest::Proposal;
use serde_json::json;

async fn target_id(cdp: &CdpClient, index: u32) -> Result<String, String> {
    let result = cdp
        .call(None, "Target.getTargets", json!({}))
        .await
        .map_err(|error| error.to_string())?;
    result["targetInfos"]
        .as_array()
        .and_then(|targets| {
            targets
                .iter()
                .filter(|target| target["type"] == "page")
                .nth(index as usize)
        })
        .and_then(|target| target["targetId"].as_str())
        .map(str::to_owned)
        .ok_or_else(|| "tab target not found".into())
}

pub(super) async fn discard(cdp: &CdpClient, index: u32) -> Result<(), String> {
    let id = target_id(cdp, index).await?;
    cdp.call(None, "Target.closeTarget", json!({"targetId":id}))
        .await
        .map(|_| ())
        .map_err(|error| error.to_string())
}

pub(super) struct RestCdp {
    pub(super) cdp: CdpClient,
}

impl crate::rest::CdpDiscard for RestCdp {
    type Error = String;

    async fn freeze(&mut self, tab: u32) -> Result<(), Self::Error> {
        let id = target_id(&self.cdp, tab).await?;
        let attached = self
            .cdp
            .call(
                None,
                "Target.attachToTarget",
                json!({"targetId":id,"flatten":true}),
            )
            .await
            .map_err(|e| e.to_string())?;
        let session = attached["sessionId"]
            .as_str()
            .ok_or("missing CDP session")?;
        self.cdp
            .call(
                Some(session),
                "Page.setWebLifecycleState",
                json!({"state":"frozen"}),
            )
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    async fn discard(&mut self, tab: u32) -> Result<(), Self::Error> {
        let result = discard(&self.cdp, tab).await;
        crate::rest::proposals::remove_tab(tab);
        result
    }

    async fn proposal(&mut self, proposal: Proposal) -> Result<(), Self::Error> {
        crate::rest::proposals::add(proposal);
        Ok(())
    }
}
