use crate::rest::{self, RestController};
use doghot_cdp::CdpClient;
use doghot_rest::{Proposal, RestConfig, RestInput, RestMachine, TabInfo};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicI32, Ordering},
    Mutex, OnceLock,
};

static PROPOSALS: OnceLock<Mutex<Vec<Proposal>>> = OnceLock::new();
static CHROMIUM_PID: AtomicI32 = AtomicI32::new(0);

fn proposals() -> &'static Mutex<Vec<Proposal>> {
    PROPOSALS.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn pending() -> Vec<Proposal> {
    proposals().lock().expect("proposal lock poisoned").clone()
}

pub fn wake() {
    let pid = CHROMIUM_PID.load(Ordering::Relaxed);
    if pid > 0 {
        let _ = crate::rest::resume_tree(pid);
    }
}

pub async fn answer(cdp: &CdpClient, id: &str, decision: &str) -> Result<String, String> {
    let proposal = pending()
        .into_iter()
        .find(|item| item.id == id)
        .ok_or("proposal not found or expired")?;
    match decision {
        "keep" => {}
        "discard" => discard(cdp, proposal.tab).await?,
        "close" => close(cdp, proposal.tab).await?,
        _ => return Err("answer must be keep, discard or close".into()),
    }
    proposals()
        .lock()
        .expect("proposal lock poisoned")
        .retain(|item| item.id != id);
    Ok(format!("proposal {id}: {decision}"))
}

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

async fn discard(cdp: &CdpClient, index: u32) -> Result<(), String> {
    let id = target_id(cdp, index).await?;
    cdp.call(None, "Target.closeTarget", json!({"targetId":id}))
        .await
        .map(|_| ())
        .map_err(|error| error.to_string())
}

async fn close(cdp: &CdpClient, index: u32) -> Result<(), String> {
    discard(cdp, index).await
}

struct RestCdp {
    cdp: CdpClient,
}

impl crate::rest::CdpDiscard for RestCdp {
    type Error = String;

    fn freeze(&mut self, tab: u32) -> Result<(), Self::Error> {
        let cdp = self.cdp.clone();
        tokio::runtime::Handle::current().block_on(async move {
            let id = target_id(&cdp, tab).await?;
            let attached = cdp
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
            cdp.call(
                Some(session),
                "Page.setWebLifecycleState",
                json!({"state":"frozen"}),
            )
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
        })
    }

    fn discard(&mut self, tab: u32) -> Result<(), Self::Error> {
        let result = tokio::runtime::Handle::current().block_on(discard(&self.cdp, tab));
        proposals()
            .lock()
            .expect("proposal lock poisoned")
            .retain(|item| item.tab != tab);
        result
    }

    fn proposal(&mut self, proposal: Proposal) -> Result<(), Self::Error> {
        let mut items = proposals().lock().expect("proposal lock poisoned");
        if !items.iter().any(|item| item.id == proposal.id) {
            items.push(proposal);
        }
        Ok(())
    }
}

pub fn start(chromium_pid: i32, cdp: CdpClient) {
    CHROMIUM_PID.store(chromium_pid, Ordering::Relaxed);
    rest::record_agent_activity();
    tokio::spawn(async move {
        let config = RestConfig::default();
        let mut controller = RestController::new(RestMachine::new(config), chromium_pid);
        let mut adapter = RestCdp { cdp: cdp.clone() };
        loop {
            let now = rest::unix_now_ms();
            let (agent, human) = rest::activity();
            let deep = now.saturating_sub(agent.max(human)) >= config.deep_after_ms;
            let mut woke_for_expiry = false;
            if deep {
                let expiry = pending().iter().map(|item| item.expires_at_ms).min();
                if let Some(expiry) = expiry {
                    if expiry > now {
                        tokio::time::sleep(std::time::Duration::from_millis(expiry - now)).await;
                        continue;
                    }
                    let _ = crate::rest::resume_tree(chromium_pid);
                    woke_for_expiry = true;
                } else {
                    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                    continue;
                }
            }
            let targets = cdp.call(None, "Target.getTargets", Value::Null).await;
            if let Ok(result) = targets {
                let tabs = result["targetInfos"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|item| item["type"] == "page")
                    .enumerate()
                    .map(|(index, item)| TabInfo {
                        id: index as u32,
                        active: index == 0 || item["attached"].as_bool().unwrap_or(false),
                        ..Default::default()
                    })
                    .collect();
                let input = RestInput {
                    last_agent_ms: agent,
                    last_human_ms: human,
                    tabs,
                };
                let tick = tokio::task::block_in_place(|| {
                    tokio::runtime::Handle::current()
                        .block_on(async { controller.tick(now, &input, &mut adapter) })
                });
                if let Err(error) = tick {
                    eprintln!("rest transition failed: {error}");
                }
                if woke_for_expiry {
                    let _ = crate::rest::pause_tree(chromium_pid);
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn proposal_store_starts_empty() {
        assert!(super::pending().is_empty());
    }
}
