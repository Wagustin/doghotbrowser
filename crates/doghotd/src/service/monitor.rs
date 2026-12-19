use super::browser::{self, BrowserHandle};
use crate::{http::HealthState, rest_runtime::HibernateCtrl, supervisor::BrowserSupervisor};
use std::{
    sync::{atomic::Ordering, Arc},
    time::{Duration, Instant},
};

pub(super) fn spawn(
    mut browser: BrowserSupervisor,
    handle: BrowserHandle,
    health: HealthState,
    hibernate: Arc<HibernateCtrl>,
) {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            if hibernate.is_sleeping() {
                browser.shutdown_graceful(Duration::from_secs(5));
                health.chromium_running.store(false, Ordering::Relaxed);
                health.cdp_pipe_connected.store(false, Ordering::Relaxed);
                health.chromium_pid.store(0, Ordering::Relaxed);
                hibernate.wait_for_wake().await;
                if let Err(error) = browser.launch().await {
                    eprintln!("Chromium wake launch failed: {error}");
                    continue;
                }
                if reattach(&mut browser, &handle, &health).await {
                    hibernate.mark_awake();
                }
                continue;
            }
            if !browser.is_running() {
                health.chromium_running.store(false, Ordering::Relaxed);
                health.cdp_pipe_connected.store(false, Ordering::Relaxed);
                health.chromium_pid.store(0, Ordering::Relaxed);
                if let Err(error) = browser.restart_after_exit(Instant::now()).await {
                    eprintln!("Chromium restart failed: {error}");
                    continue;
                }
                let _ = reattach(&mut browser, &handle, &health).await;
            }
        }
    });
}

async fn reattach(
    browser: &mut BrowserSupervisor,
    handle: &BrowserHandle,
    health: &HealthState,
) -> bool {
    loop {
        if !browser.is_running() {
            return false;
        }
        let Some(cdp) = browser.cdp().cloned() else {
            return false;
        };
        let Some(pid) = browser.child_id() else {
            return false;
        };
        match browser::attach(cdp, pid).await {
            Ok(live) => {
                crate::rest_runtime::set_chromium_pid(pid as i32);
                health.chromium_pid.store(pid as i32, Ordering::Relaxed);
                *handle.write().await = live;
                health.chromium_running.store(true, Ordering::Relaxed);
                health.cdp_pipe_connected.store(true, Ordering::Relaxed);
                return true;
            }
            Err(error) => {
                eprintln!("Chromium reattach failed: {error}");
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
}
