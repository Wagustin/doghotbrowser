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
use std::{
    error::Error,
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
    let driver_kind = crate::driver::Kind::from_env()?;
    let vault = Arc::new(crate::vault::Vault::from_config(&settings.vault));
    std::fs::create_dir_all(&settings.profile_dir)?;
    std::fs::create_dir_all(&settings.state_dir)?;
    browser::init_file_dirs(&settings.state_dir);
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
            driver: driver_kind,
        },
        None,
    );
    eprintln!(
        "doghot startup: launching Chromium on {}",
        xvnc.display_name()
    );
    browser.launch().await?;
    let driver = browser
        .driver()
        .ok_or("browser driver unavailable")?
        .clone();
    let pid = browser.child_id().ok_or("Chromium process unavailable")?;
    let live = browser::attach(driver.clone(), pid).await?;
    driver.watch_dialogs(&live.session);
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
        if pid > 0 {
            // In pause rest mode Chromium is stopped and could not handle the quit.
            let _ = crate::rest::resume_tree(pid);
            // A regular quit writes cookies and session data to disk; a signal may not.
            let driver = handle_clone.read().await.driver.clone();
            // Bounded: a hung browser must not eat the container stop grace period.
            let _ = tokio::time::timeout(std::time::Duration::from_secs(2), driver.close()).await;
            if !exited_within(pid, 50).await {
                eprintln!("doghot shutdown: Chromium did not quit when asked; sending SIGTERM");
                // SAFETY: pid is our Chromium child.
                unsafe { libc::kill(pid, libc::SIGTERM) };
                exited_within(pid, 20).await;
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
    if driver_kind == crate::driver::Kind::Computer {
        let (handle, rfb) = (handle.clone(), rfb.clone());
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                if rfb.is_human_active() {
                    handle.read().await.driver.deny_file_choosers();
                }
            }
        });
    }
    let state = AppState {
        browser: handle,
        display,
        view_cache: crate::actions::ViewCache::default(),
        pace: doghot_human::Pace::parse(&settings.human.pace),
        vault,
        guard,
        mode,
        tokens: crate::auth::Tokens::new(settings.agent_token, settings.human_token),
        rfb,
        socket: settings.socket,
    };
    serve_viewer(state.clone()).await?;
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
        .with_state(state);
    let app = http::router(health)
        .merge(routes)
        .merge(crate::web::router())
        .layer(axum::middleware::from_fn(host_guard));
    let listener = tokio::net::TcpListener::bind(&settings.http_addr).await?;
    eprintln!("doghot startup: HTTP listening on {}", settings.http_addr);
    axum::serve(listener, app).await?;
    Ok(())
}

/// The remote help viewer listens apart so only its routes can be published.
async fn serve_viewer(state: AppState) -> Result<(), Box<dyn Error>> {
    let Some(addr) = std::env::var("DOGHOT_VIEWER_ADDR")
        .ok()
        .filter(|v| !v.trim().is_empty())
    else {
        return Ok(());
    };
    if state.guard.viewer.config().is_none() {
        return Err(
            "DOGHOT_VIEWER_ADDR needs DOGHOT_VIEWER_URL, an origin such as \
                    https://help.example.com"
                .into(),
        );
    }
    let pin = std::env::var("DOGHOT_VIEWER_PIN").unwrap_or_default();
    if !pin.trim().is_empty() && !state.guard.viewer.has_pin() {
        return Err("DOGHOT_VIEWER_PIN needs at least 8 characters".into());
    }
    crate::guard::handoff::code_approves()?;
    let listener = tokio::net::TcpListener::bind(addr.trim()).await?;
    eprintln!("doghot startup: remote help viewer listening on {addr}");
    let app = super::viewer::router(state);
    tokio::spawn(async move {
        if let Err(error) = axum::serve(listener, app).await {
            eprintln!("doghot: remote help viewer stopped: {error}");
        }
    });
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

/// Polls every 100 ms until the process is gone or a zombie.
async fn exited_within(pid: i32, polls: u32) -> bool {
    for _ in 0..polls {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        let running = stat
            .rsplit_once(')')
            .is_some_and(|(_, rest)| !rest.trim_start().starts_with('Z'));
        if !running {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    false
}

/// Stops DNS rebinding: without a token, only local host names are served.
async fn host_guard(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::http::{header, HeaderValue, StatusCode};
    use axum::response::IntoResponse;
    if request.headers().contains_key(header::AUTHORIZATION) {
        return next.run(request).await;
    }
    let host = request
        .headers()
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    let extra = std::env::var("DOGHOT_ALLOWED_HOSTS").unwrap_or_default();
    if !host_allowed(host, &extra) {
        return StatusCode::MISDIRECTED_REQUEST.into_response();
    }
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert("x-frame-options", HeaderValue::from_static("DENY"));
    headers.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        "content-security-policy",
        HeaderValue::from_static("frame-ancestors 'none'"),
    );
    response
}

fn host_allowed(host: &str, extra: &str) -> bool {
    let name = match host.rsplit_once(':') {
        Some((name, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    }
    .to_ascii_lowercase();
    matches!(name.as_str(), "127.0.0.1" | "localhost" | "[::1]")
        || extra
            .split(',')
            .any(|allowed| allowed.trim().eq_ignore_ascii_case(&name) && !name.is_empty())
}

#[cfg(test)]
mod host_tests {
    use super::host_allowed;

    #[test]
    fn only_local_or_listed_hosts_pass() {
        assert!(host_allowed("127.0.0.1:7301", ""));
        assert!(host_allowed("localhost", ""));
        assert!(host_allowed("[::1]:7300", ""));
        assert!(host_allowed("box.lan:7300", "box.lan"));
        assert!(!host_allowed("evil.test", ""));
        assert!(!host_allowed("", ""));
    }
}
