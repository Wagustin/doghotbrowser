use super::{
    browser::{self, BrowserHandle},
    handlers::{self, AppState},
    monitor,
    settings::load,
};
use crate::{
    http,
    rest_runtime::HibernateCtrl,
    rfb::RfbHub,
    supervisor::{BrowserSupervisor, ChromiumConfig},
};
use axum::{
    routing::{get, post},
    Router,
};
use std::{
    error::Error,
    sync::{atomic::Ordering, Arc},
};

pub(crate) fn serve(path: &str) -> Result<(), Box<dyn Error>> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    runtime.block_on(run(path))
}

async fn run(path: &str) -> Result<(), Box<dyn Error>> {
    let settings = load(path)?;
    std::fs::create_dir_all(&settings.profile_dir)?;
    std::fs::create_dir_all(&settings.state_dir)?;
    if let Some(parent) = settings.socket.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut xvnc = doghot_x11::server::XvncServer::spawn(&doghot_x11::server::XvncConfig {
        display: settings.display.clone(),
        socket: settings.socket.clone(),
        width: settings.width,
        height: settings.height,
        depth: 24,
    })
    .map_err(|error| format!("start Xvnc: {error:?}"))?;
    let mut display_error = String::new();
    let mut connected = None;
    for _ in 0..50 {
        match doghot_x11::input::Display::connect(xvnc.display_name()) {
            Ok(d) => {
                connected = Some(d);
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
    let display = Arc::new(connected.ok_or_else(|| {
        format!(
            "cannot connect to Xvnc display {} after 5 seconds: {display_error}",
            xvnc.display_name()
        )
    })?);
    let mut browser = BrowserSupervisor::new(
        ChromiumConfig {
            binary: settings.chromium,
            profile: settings.profile_dir.clone(),
            display: settings.display,
            width: settings.width,
            height: settings.height,
            opts: settings.browser,
        },
        None,
    );
    eprintln!(
        "doghot startup: launching Chromium on {}",
        xvnc.display_name()
    );
    browser.launch().await?;
    let cdp = browser.cdp().ok_or("CDP pipe unavailable")?.clone();
    let pid = browser.child_id().ok_or("Chromium process unavailable")?;
    let live = browser::attach(cdp, pid).await?;
    let handle: BrowserHandle = Arc::new(tokio::sync::RwLock::new(live));
    let rfb = RfbHub::default();
    let hibernate = Arc::new(HibernateCtrl::new(settings.rest.deep_mode.clone()));
    crate::rest_runtime::start(
        handle.clone(),
        settings.rest.clone(),
        rfb.clone(),
        hibernate.clone(),
    )
    .map_err(|error| format!("invalid rest configuration: {error}"))?;
    let health = http::HealthState::new(settings.profile_dir);
    health.xvnc_running.store(true, Ordering::Relaxed);
    health.chromium_running.store(true, Ordering::Relaxed);
    health.cdp_pipe_connected.store(true, Ordering::Relaxed);
    health.chromium_pid.store(pid as i32, Ordering::Relaxed);
    monitor::spawn(browser, handle.clone(), health.clone(), hibernate);
    let routes = Router::new()
        .route("/mcp", post(handlers::mcp_handler))
        .route("/vnc", get(handlers::vnc_handler))
        .route("/control", post(handlers::control_handler))
        .with_state(AppState {
            browser: handle,
            display,
            view_cache: crate::actions::ViewCache::default(),
            pace: doghot_human::Pace::parse(&settings.human.pace),
            vault: Arc::new(crate::vault::Vault::from_config(&settings.vault)),
            tokens: crate::auth::Tokens::new(settings.agent_token, settings.human_token),
            rfb,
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
