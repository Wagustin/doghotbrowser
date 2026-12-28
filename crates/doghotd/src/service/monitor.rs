use super::{
    browser::{self, BrowserHandle},
    handlers::DisplayHandle,
};
use crate::{http::HealthState, rest_runtime::HibernateCtrl, supervisor::BrowserSupervisor};
use doghot_x11::server::{clean_x11_locks, XvncConfig, XvncServer};
use std::{
    sync::{atomic::Ordering, Arc},
    time::{Duration, Instant},
};

pub(super) async fn connect_display(
    xvnc: &mut XvncServer,
    socket: &std::path::Path,
) -> Result<Arc<doghot_x11::input::Display>, String> {
    let mut last_err = String::new();
    for _ in 0..200 {
        if !xvnc.is_running() {
            return Err(format!(
                "Xvnc exited while initializing display {}: {last_err}",
                xvnc.display_name()
            ));
        }
        if socket.exists() {
            match doghot_x11::input::Display::connect(xvnc.display_name()) {
                Ok(d) => return Ok(Arc::new(d)),
                Err(error) => last_err = format!("{error:?}"),
            }
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    Err(format!(
        "cannot connect to Xvnc display {} after 5 seconds: {last_err}",
        xvnc.display_name()
    ))
}

pub(super) fn clear_display(display: &DisplayHandle) {
    let mut slot = display.lock().unwrap_or_else(|e| e.into_inner());
    *slot = None;
}

pub(super) fn set_display(display: &DisplayHandle, next: Arc<doghot_x11::input::Display>) {
    let mut slot = display.lock().unwrap_or_else(|e| e.into_inner());
    *slot = Some(next);
}

pub(super) fn spawn(
    mut xvnc: Option<XvncServer>,
    xvnc_cfg: XvncConfig,
    display: DisplayHandle,
    mut browser: BrowserSupervisor,
    handle: BrowserHandle,
    health: HealthState,
    hibernate: Arc<HibernateCtrl>,
) {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            if hibernate.is_sleeping() {
                let was_on = crate::actions::active_url(&handle).await;
                clear_display(&display);
                browser.shutdown_graceful(Duration::from_secs(5)).await;
                health.chromium_running.store(false, Ordering::Relaxed);
                health.cdp_pipe_connected.store(false, Ordering::Relaxed);
                health.chromium_pid.store(0, Ordering::Relaxed);
                if let Some(mut server) = xvnc.take() {
                    server.stop();
                } else {
                    clean_x11_locks(&xvnc_cfg.display, &xvnc_cfg.socket);
                }
                health.xvnc_running.store(false, Ordering::Relaxed);
                hibernate.wait_for_wake().await;
                clean_x11_locks(&xvnc_cfg.display, &xvnc_cfg.socket);
                let mut next_xvnc = match XvncServer::spawn(&xvnc_cfg) {
                    Ok(s) => s,
                    Err(error) => {
                        eprintln!("Xvnc wake spawn failed: {error:?}");
                        continue;
                    }
                };
                match connect_display(&mut next_xvnc, &xvnc_cfg.socket).await {
                    Ok(fresh) => {
                        set_display(&display, fresh);
                        health.xvnc_running.store(true, Ordering::Relaxed);
                        xvnc = Some(next_xvnc);
                    }
                    Err(error) => {
                        next_xvnc.stop();
                        eprintln!("Xvnc wake connect failed: {error}");
                        continue;
                    }
                }
                if let Err(error) = browser.launch().await {
                    eprintln!("Chromium wake launch failed: {error}");
                    continue;
                }
                if reattach(&mut browser, &handle, &health).await {
                    crate::actions::return_to(&handle, was_on.as_deref()).await;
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
                if reattach(&mut browser, &handle, &health).await {
                    crate::actions::return_to(&handle, None).await;
                }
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
        let Some(driver) = browser.driver().cloned() else {
            return false;
        };
        let Some(pid) = browser.child_id() else {
            return false;
        };
        match browser::attach(driver.clone(), pid).await {
            Ok(live) => {
                driver.watch_dialogs(&live.session);
                crate::rest_runtime::set_chromium_pid(pid as i32);
                health.chromium_pid.store(pid as i32, Ordering::Relaxed);
                let session = live.session.clone();
                *handle.write().await = live;
                // Without this the first read after waking returns an empty page.
                let _ = crate::code::wait_hydrate::capture_hydrated(
                    &crate::actions::ViewCache::default(),
                    &driver,
                    &session,
                    "load",
                    8_000,
                )
                .await;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn hibernate_ctrl_cycles_sleep_wake_ready() {
        let ctrl = Arc::new(HibernateCtrl::new("hibernate".into()));
        assert!(ctrl.begin_hibernate());
        assert!(ctrl.is_sleeping());
        let woken = ctrl.clone();
        let waiter = tokio::spawn(async move {
            woken.wait_for_wake().await;
            woken.mark_awake();
        });
        ctrl.wait_until_awake(Duration::from_secs(2)).await.unwrap();
        waiter.await.unwrap();
        assert!(!ctrl.is_sleeping());
    }
}
