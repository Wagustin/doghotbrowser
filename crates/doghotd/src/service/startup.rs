use super::{
    browser::{self, BrowserHandle},
    guard_http,
    handlers::{self, AppState, DisplayHandle},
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
use doghot_x11::server::{clean_x11_locks, XvncConfig, XvncServer};
use serde_json::json;
use std::{
    error::Error,
    io::Read,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::{atomic::Ordering, Arc, Mutex},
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
    validate_tokens(
        &settings,
        std::env::var("DOGHOT_INSECURE_DEV").ok().as_deref() == Some("1"),
    )?;
    std::fs::create_dir_all(&settings.profile_dir)?;
    std::fs::create_dir_all(&settings.state_dir)?;
    if std::env::var("DOGHOT_EPHEMERAL")
        .ok()
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
    {
        let _ = std::fs::remove_dir_all(settings.profile_dir.join("Default"));
    }
    let guard = Arc::new(crate::guard::Guard::from_env(&settings.state_dir));
    let mode = crate::code::ServerMode::from_env();
    if let Some(parent) = settings.socket.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let xvnc_cfg = XvncConfig {
        display: settings.display.clone(),
        socket: settings.socket.clone(),
        width: settings.width,
        height: settings.height,
        depth: 24,
    };
    clean_x11_locks(&xvnc_cfg.display, &xvnc_cfg.socket);
    let mut xvnc =
        XvncServer::spawn(&xvnc_cfg).map_err(|error| format!("start Xvnc: {error:?}"))?;
    let initial_display = monitor::connect_display(&mut xvnc, &xvnc_cfg.socket)
        .await
        .map_err(|e| format!("initial Xvnc connect: {e}"))?;
    let display: DisplayHandle = Arc::new(Mutex::new(Some(initial_display)));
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
    let health = http::HealthState::new(settings.profile_dir)
        .with_rfb(rfb.clone())
        .with_guard(guard.clone());
    health.xvnc_running.store(true, Ordering::Relaxed);
    health.chromium_running.store(true, Ordering::Relaxed);
    health.cdp_pipe_connected.store(true, Ordering::Relaxed);
    health.chromium_pid.store(pid as i32, Ordering::Relaxed);
    let term_health = health.clone();
    let handle_clone = handle.clone();
    tokio::spawn(async move {
        use tokio::signal::unix::{signal, SignalKind};
        let Ok(mut term) = signal(SignalKind::terminate()) else {
            return;
        };
        term.recv().await;
        let pid = term_health.chromium_pid.load(Ordering::Relaxed);
        // First, try to gracefully close the browser via CDP
        if pid > 0 {
            let cdp = &handle_clone.read().await.cdp;
            let _ = cdp.call(None, "Browser.close", json!({})).await;
            // Wait up to 5 s for the process to terminate
            let mut waited = 0u64;
            while waited < 5 {
                // Check /proc/<pid>/stat: process gone or in zombie state (Z) means terminated
                let stat_path = format!("/proc/{}/stat", pid);
                if let Ok(mut stat_file) = std::fs::File::open(&stat_path) {
                    let mut stat_content = String::new();
                    let _ = stat_file.read_to_string(&mut stat_content);
                    if let Some(state) = stat_content.split_whitespace().nth(2) {
                        if state == "Z" || state == "z" {
                            break; // zombie state -> consider terminated
                        }
                    }
                }
                // Also check if process still exists via kill -0
                let still_alive = std::process::Command::new("sh")
                    .args(["-c", &format!("kill -0 {} 2>/dev/null", pid)])
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false);
                if !still_alive {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                waited += 1;
            }
            // If still alive after waiting, send SIGTERM
            if waited >= 5 {
                // SAFETY: pid is our Chromium child; SIGTERM makes it flush cookies to disk.
                unsafe { libc::kill(pid, libc::SIGTERM) };
            }
        }
        std::process::exit(0);
    });
    monitor::spawn(
        Some(xvnc),
        xvnc_cfg,
        display.clone(),
        browser,
        handle.clone(),
        health.clone(),
        hibernate,
    );
    let routes = Router::new()
        .route("/mcp", post(handlers::mcp_handler))
        .route("/vnc", get(handlers::vnc_handler))
        .route("/watch", post(handlers::watch_handler))
        .route("/control", post(handlers::control_handler))
        .route("/release", post(handlers::release_handler))
        .route("/catalog", get(guard_http::catalog_handler))
        .route("/query", post(guard_http::query_handler))
        .route("/execute", post(guard_http::execute_handler))
        .route("/approve", post(guard_http::approve_handler))
        .route("/approvals", get(guard_http::approvals_handler))
        .route("/deny", post(guard_http::deny_handler))
        .route("/audit", get(guard_http::audit_handler))
        .route("/reset", post(guard_http::reset_handler))
        .with_state(AppState {
            browser: handle,
            display,
            view_cache: crate::actions::ViewCache::default(),
            pace: doghot_human::Pace::parse(&settings.human.pace),
            vault: Arc::new(crate::vault::Vault::from_config(&settings.vault)),
            guard,
            mode,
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
    Ok(())
}

pub(super) fn validate_tokens(
    settings: &super::settings::Settings,
    insecure_dev: bool,
) -> Result<(), Box<dyn Error>> {
    let local_dev = insecure_dev
        && settings
            .http_addr
            .parse::<SocketAddr>()
            .is_ok_and(|addr| addr.ip() == IpAddr::V4(Ipv4Addr::LOCALHOST));
    if local_dev {
        return Ok(());
    }
    if settings.agent_token.len() < 32
        || settings.human_token.len() < 32
        || settings.agent_token == settings.human_token
    {
        return Err("agent and human tokens must be distinct and at least 32 characters".into());
    }
    Ok(())
}
