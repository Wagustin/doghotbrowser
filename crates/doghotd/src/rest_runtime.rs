use crate::{
    rest::{self, RestController},
    rfb::RfbHub,
    service::browser::BrowserHandle,
};
use doghot_cdp::CdpClient;
use doghot_rest::{RestConfig, RestInput, RestMachine};
use serde_json::json;
use std::{
    sync::{
        atomic::{AtomicI32, AtomicU8, Ordering},
        Arc, OnceLock,
    },
    time::Duration,
};

mod cdp;
mod config;
pub mod hibernate;
#[cfg(test)]
#[path = "rest_runtime/tests.rs"]
mod tests;

pub use hibernate::HibernateCtrl;

static CHROMIUM_PID: AtomicI32 = AtomicI32::new(0);
static REST_STATE: AtomicU8 = AtomicU8::new(0);
static HIBERNATE: OnceLock<Arc<HibernateCtrl>> = OnceLock::new();
pub use hibernate::InFlight;

pub fn state() -> &'static str {
    match REST_STATE.load(Ordering::Relaxed) {
        1 => "light",
        2 => "deep",
        _ => "active",
    }
}

pub fn is_hibernated() -> bool {
    HIBERNATE.get().is_some_and(|ctrl| ctrl.is_hibernated())
}

pub fn deep_mode() -> &'static str {
    HIBERNATE
        .get()
        .map(|ctrl| ctrl.deep_mode())
        .unwrap_or("hibernate")
}

async fn publish_level(cdp: &CdpClient, level: u8) {
    if REST_STATE.swap(level, Ordering::Relaxed) != level && level > 0 {
        if let Err(error) = cdp
            .call(
                None,
                "Memory.simulatePressureNotification",
                json!({"level": "critical"}),
            )
            .await
        {
            eprintln!("rest memory pressure notification failed: {error}");
        }
        if level == 1 {
            crate::meminfo::try_cgroup_reclaim(128 * 1024 * 1024);
        }
    }
}

pub fn set_chromium_pid(pid: i32) {
    CHROMIUM_PID.store(pid, Ordering::Relaxed);
}

pub use cdp::{answer, pending_json};

pub fn wake() {
    REST_STATE.store(0, Ordering::Relaxed);
    if let Some(ctrl) = HIBERNATE.get() {
        if ctrl.is_sleeping() {
            ctrl.request_wake();
            return;
        }
    }
    let pid = CHROMIUM_PID.load(Ordering::Relaxed);
    if pid > 0 {
        let _ = crate::rest::resume_tree(pid);
    }
}

pub async fn wake_and_wait(timeout: Duration) -> Result<(), String> {
    REST_STATE.store(0, Ordering::Relaxed);
    if let Some(ctrl) = HIBERNATE.get() {
        if ctrl.is_sleeping() {
            return ctrl.wait_until_awake(timeout).await;
        }
    }
    wake();
    Ok(())
}

pub fn start(
    browser: BrowserHandle,
    config: doghot_proto::Config,
    rfb: RfbHub,
    hibernate: Arc<HibernateCtrl>,
) -> Result<(), String> {
    let _ = HIBERNATE.set(hibernate.clone());
    rest::record_agent_activity();
    let cfg = RestConfig {
        light_after_ms: config::parse_duration(&config.light_after)?,
        deep_after_ms: config::parse_duration(&config.deep_after)?,
        proposal_ttl_ms: config::parse_duration(&config.proposal_ttl)?,
        heavy_bg_mb: config.heavy_bg_mb,
        heavy_bg_for_ms: config::parse_duration(&config.heavy_bg_for)?,
        kill_tab_mb: config.kill_tab_mb,
    };
    tokio::spawn(async move {
        let (deep_after_ms, light_after_ms) = (cfg.deep_after_ms, cfg.light_after_ms);
        let use_hibernate = hibernate.deep_mode() == "hibernate";
        let mut controller = RestController::new(RestMachine::new(cfg), 0);
        let mut last_level = u8::MAX;
        let mut last_sample = std::time::Instant::now();
        loop {
            if hibernate.is_sleeping() {
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            }
            let (cdp, pid) = {
                let live = browser.read().await;
                (live.cdp.clone(), live.pid as i32)
            };
            CHROMIUM_PID.store(pid, Ordering::Relaxed);
            controller.set_pid(pid);
            let now = rest::unix_now_ms();
            let (agent, human) = rest::activity();
            let idle_ms = now.saturating_sub(agent.max(human));
            let deep = idle_ms >= deep_after_ms;
            if deep && state() == "deep" && !use_hibernate {
                tokio::time::sleep(Duration::from_secs(5)).await;
                continue;
            }
            // Reading the memory of every process costs CPU, so an unchanged
            // awake level is sampled rarely; deep rest still ticks each second.
            let current = if deep {
                2
            } else {
                u8::from(idle_ms >= light_after_ms)
            };
            if current == last_level && current != 2 && last_sample.elapsed().as_secs() < 15 {
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            }
            last_level = current;
            last_sample = std::time::Instant::now();
            if let Ok(result) = cdp.call(None, "Target.getTargets", json!({})).await {
                let renderer_mb = crate::meminfo::snapshot(pid).renderer_pss_mb;
                let human_busy = rfb.human_in_control();
                let tabs = cdp::build_tabs(&result, renderer_mb, human_busy);
                let input = RestInput {
                    last_agent_ms: agent,
                    last_human_ms: human,
                    tabs,
                };
                let mut adapter = cdp::RestCdp { cdp: cdp.clone() };
                let allow_sigstop = !use_hibernate;
                match controller
                    .tick_with_pause(now, &input, &mut adapter, allow_sigstop)
                    .await
                {
                    Ok(wants_pause) => {
                        let level = if deep {
                            2
                        } else if idle_ms >= light_after_ms {
                            1
                        } else {
                            0
                        };
                        publish_level(&cdp, level).await;
                        let (latest_agent, latest_human) = rest::activity();
                        let still_idle =
                            now.saturating_sub(latest_agent.max(latest_human)) >= deep_after_ms;
                        if wants_pause
                            && use_hibernate
                            && still_idle
                            && !human_busy
                            && !rfb.has_active_clients()
                            && pid > 0
                            && hibernate::try_begin_hibernate(&hibernate)
                        {
                            // SAFETY: pid belongs to our Chromium child; SIGTERM is graceful.
                            unsafe {
                                libc::kill(pid, libc::SIGTERM);
                            }
                        }
                    }
                    Err(error) => eprintln!("rest transition failed: {error}"),
                }
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    });
    Ok(())
}
