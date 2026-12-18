use super::{
    browser::{self, BrowserHandle},
    handlers::{self, AppState},
    settings::load,
};
use crate::{
    http,
    rfb::RfbHub,
    supervisor::{BrowserSupervisor, ChromiumConfig},
};
use axum::{
    routing::{get, post},
    Router,
};
use std::{error::Error, sync::Arc};

pub(crate) fn serve(path: &str) -> Result<(), Box<dyn Error>> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(run(path))
}

async fn run(path: &str) -> Result<(), Box<dyn Error>> {
    let settings = load(path)?;
    std::fs::create_dir_all(&settings.state_dir)?;
    let mut xvnc = doghot_x11::server::XvncServer::spawn(&doghot_x11::server::XvncConfig {
        display: settings.display.clone(),
        socket: settings.socket.clone(),
        width: settings.width,
        height: settings.height,
        depth: 24,
    })
    .map_err(|error| format!("start Xvnc: {error:?}"))?;
    let mut display_error = String::new();
    let mut display_connected = false;
    for _ in 0..50 {
        match doghot_x11::input::Display::connect(xvnc.display_name()) {
            Ok(display) => {
                drop(display);
                display_connected = true;
                break;
            }
            Err(error) => display_error = format!("{error:?}"),
        }
        if !xvnc.is_running() {
            return Err(format!(
                "Xvnc exited while initializing display {}: {display_error}",
                xvnc.display_name()
            )
            .into());
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    if !display_connected {
        return Err(format!(
            "cannot connect to Xvnc display {} after 5 seconds: {display_error}",
            xvnc.display_name()
        )
        .into());
    }
    let display = Arc::new(
        doghot_x11::input::Display::connect(xvnc.display_name())
            .map_err(|e| format!("connect Xvnc display {}: {e:?}", xvnc.display_name()))?,
    );
    let mut browser = BrowserSupervisor::new(
        ChromiumConfig {
            binary: settings.chromium,
            profile: settings.profile_dir.clone(),
            display: settings.display,
            width: settings.width,
            height: settings.height,
            extra_args: Vec::new(),
        },
        None,
    );
    eprintln!(
        "doghot startup: launching Chromium on {}",
        xvnc.display_name()
    );
    browser.launch().await?;
    let cdp = browser.cdp().ok_or("CDP pipe unavailable")?.clone();
    eprintln!("doghot startup: checking Chromium CDP handshake");
    let pid = browser.child_id().ok_or("Chromium process unavailable")?;
    crate::rest_runtime::start(pid as i32, cdp.clone(), settings.rest.clone())
        .map_err(|error| format!("invalid rest configuration: {error}"))?;
    let live = browser::attach(cdp, pid).await?;
    let handle: BrowserHandle = Arc::new(tokio::sync::RwLock::new(live));
    let health = http::HealthState::new(settings.profile_dir);
    health
        .xvnc_running
        .store(true, std::sync::atomic::Ordering::Relaxed);
    health
        .chromium_running
        .store(true, std::sync::atomic::Ordering::Relaxed);
    health
        .cdp_pipe_connected
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let monitor_handle = handle.clone();
    let monitor_health = health.clone();
    tokio::spawn(async move {
        let mut browser = browser;
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            if !browser.is_running() {
                monitor_health
                    .chromium_running
                    .store(false, std::sync::atomic::Ordering::Relaxed);
                monitor_health
                    .cdp_pipe_connected
                    .store(false, std::sync::atomic::Ordering::Relaxed);
                if let Err(error) = browser.restart_after_exit(std::time::Instant::now()).await {
                    eprintln!("Chromium restart failed: {error}");
                    continue;
                }
                loop {
                    if !browser.is_running() {
                        break;
                    }
                    let Some(cdp) = browser.cdp().cloned() else {
                        break;
                    };
                    let Some(pid) = browser.child_id() else {
                        break;
                    };
                    match browser::attach(cdp, pid).await {
                        Ok(live) => {
                            crate::rest_runtime::set_chromium_pid(pid as i32);
                            *monitor_handle.write().await = live;
                            monitor_health
                                .chromium_running
                                .store(true, std::sync::atomic::Ordering::Relaxed);
                            monitor_health
                                .cdp_pipe_connected
                                .store(true, std::sync::atomic::Ordering::Relaxed);
                            break;
                        }
                        Err(error) => {
                            eprintln!("Chromium reattach failed: {error}");
                            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                        }
                    }
                }
            }
        }
    });
    let routes = Router::new()
        .route("/mcp", post(handlers::mcp_handler))
        .route("/vnc", get(handlers::vnc_handler))
        .route("/control", post(handlers::control_handler))
        .with_state(AppState {
            browser: handle,
            display,
            tokens: crate::auth::Tokens::new(settings.agent_token, settings.human_token),
            rfb: RfbHub::default(),
            socket: settings.socket,
        });
    let app = http::router(health)
        .merge(routes)
        .merge(crate::web::router());
    let listener = tokio::net::TcpListener::bind(&settings.http_addr).await?;
    eprintln!("doghot startup: HTTP listening on {}", settings.http_addr);
    axum::serve(listener, app).await?;
    drop(xvnc);
    Ok(())
}
