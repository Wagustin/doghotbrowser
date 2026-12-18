use super::{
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
use serde_json::{json, Value};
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
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        cdp.call(None, "Browser.getVersion", json!({})),
    )
        .await
        .map_err(|_| "Chromium CDP Browser.getVersion timed out")?
        .map_err(|error| {
            let status = browser
                .child_id()
                .and_then(|pid| std::fs::read_to_string(format!("/proc/{pid}/stat")).ok())
                .map(|stat| format!("; Chromium process stat: {}", stat.trim()))
                .unwrap_or_default();
            format!("Chromium CDP startup handshake failed: {error}{status}; check browser binary, DISPLAY, sandbox policy, and pipe descriptors")
        })?;
    eprintln!("doghot startup: CDP handshake ready; listing targets");
    let targets = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        cdp.call(None, "Target.getTargets", json!({})),
    )
    .await
    .map_err(|_| "Chromium CDP Target.getTargets timed out")??;
    let target = targets
        .pointer("/targetInfos")
        .and_then(Value::as_array)
        .and_then(|items| items.iter().find(|item| item["type"] == "page"))
        .and_then(|item| item["targetId"].as_str())
        .ok_or("no browser page target")?;
    eprintln!("doghot startup: attaching to page target");
    let attached = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        cdp.call(
            None,
            "Target.attachToTarget",
            json!({"targetId":target,"flatten":true}),
        ),
    )
    .await
    .map_err(|_| "Chromium CDP Target.attachToTarget timed out")??;
    let session = attached["sessionId"]
        .as_str()
        .ok_or("target attach returned no session")?
        .to_owned();
    let pid = browser.child_id().ok_or("Chromium process unavailable")?;
    crate::rest_runtime::start(pid as i32, cdp.clone());
    tokio::spawn(async move {
        let mut browser = browser;
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            if !browser.is_running() {
                if let Err(error) = browser.restart_after_exit(std::time::Instant::now()).await {
                    eprintln!("Chromium restart failed: {error}");
                }
            }
        }
    });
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
    let routes = Router::new()
        .route("/mcp", post(handlers::mcp_handler))
        .route("/vnc", get(handlers::vnc_handler))
        .route("/control", post(handlers::control_handler))
        .with_state(AppState {
            cdp,
            session,
            display,
            tokens: crate::auth::Tokens::new(settings.agent_token, settings.human_token),
            rfb: RfbHub::default(),
            _rest: settings.rest,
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
