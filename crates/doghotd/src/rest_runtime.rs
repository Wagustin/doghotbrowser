use crate::rest::{self, RestController};
use doghot_cdp::CdpClient;
use doghot_rest::{Proposal, RestConfig, RestInput, RestMachine, TabInfo};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicI32, AtomicU8, Ordering};

mod cdp;
mod config;
#[cfg(test)]
#[path = "rest_runtime/tests.rs"]
mod tests;

static CHROMIUM_PID: AtomicI32 = AtomicI32::new(0);
static REST_STATE: AtomicU8 = AtomicU8::new(0);

pub fn state() -> &'static str {
    match REST_STATE.load(Ordering::Relaxed) {
        1 => "light",
        2 => "deep",
        _ => "active",
    }
}

async fn publish_level(cdp: &CdpClient, level: u8) {
    if REST_STATE.swap(level, Ordering::Relaxed) != level && level > 0 {
        if let Err(error) = cdp
            .call(
                None,
                "Memory.simulatePressureNotification",
                json!({"level": if level == 1 {"moderate"} else {"critical"}}),
            )
            .await
        {
            eprintln!("rest memory pressure notification failed: {error}");
        }
    }
}

pub fn set_chromium_pid(pid: i32) {
    CHROMIUM_PID.store(pid, Ordering::Relaxed);
}

pub fn pending() -> Vec<Proposal> {
    crate::rest::proposals::list()
}

pub fn pending_json() -> Vec<Value> {
    pending()
        .into_iter()
        .map(|proposal| {
            json!({
                "id": proposal.id,
                "tab": proposal.tab,
                "expires_at_ms": proposal.expires_at_ms,
                "reason": proposal.reason
            })
        })
        .collect()
}

pub fn wake() {
    REST_STATE.store(0, Ordering::Relaxed);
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
        "close" => close(cdp, proposal.tab).await?,
        _ => return Err("answer must be keep or close".into()),
    }
    crate::rest::proposals::remove_id(id);
    Ok(format!("proposal {id}: {decision}"))
}

async fn close(cdp: &CdpClient, index: u32) -> Result<(), String> {
    cdp::discard(cdp, index).await
}

pub fn start(
    chromium_pid: i32,
    cdp: CdpClient,
    config: doghot_proto::Config,
) -> Result<(), String> {
    CHROMIUM_PID.store(chromium_pid, Ordering::Relaxed);
    rest::record_agent_activity();
    let config = RestConfig {
        light_after_ms: config::parse_duration(&config.light_after)?,
        deep_after_ms: config::parse_duration(&config.deep_after)?,
        proposal_ttl_ms: config::parse_duration(&config.proposal_ttl)?,
        heavy_bg_mb: config.heavy_bg_mb,
        heavy_bg_for_ms: config::parse_duration(&config.heavy_bg_for)?,
        kill_tab_mb: config.kill_tab_mb,
    };
    tokio::spawn(async move {
        let deep_after_ms = config.deep_after_ms;
        let light_after_ms = config.light_after_ms;
        let mut controller = RestController::new(RestMachine::new(config), chromium_pid);
        let mut adapter = cdp::RestCdp { cdp: cdp.clone() };
        loop {
            let now = rest::unix_now_ms();
            let (agent, human) = rest::activity();
            let deep = now.saturating_sub(agent.max(human)) >= deep_after_ms;
            let mut woke_for_expiry = false;
            if deep && state() == "deep" {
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
            let targets = cdp.call(None, "Target.getTargets", json!({})).await;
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
                let tick = controller.tick(now, &input, &mut adapter).await;
                let idle_ms = now.saturating_sub(agent.max(human));
                let level = if idle_ms >= deep_after_ms {
                    2
                } else if idle_ms >= light_after_ms {
                    1
                } else {
                    0
                };
                publish_level(&cdp, level).await;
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
    Ok(())
}
