use axum::{extract::State, http::StatusCode, response::IntoResponse, routing::get, Json, Router};
use serde_json::{json, Value};
use std::{
    net::SocketAddr,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

#[derive(Clone)]
pub struct HealthState {
    pub xvnc_running: Arc<AtomicBool>,
    pub chromium_running: Arc<AtomicBool>,
    pub cdp_pipe_connected: Arc<AtomicBool>,
    pub profile: PathBuf,
}

impl HealthState {
    pub fn new(profile: PathBuf) -> Self {
        Self {
            xvnc_running: Arc::new(AtomicBool::new(false)),
            chromium_running: Arc::new(AtomicBool::new(false)),
            cdp_pipe_connected: Arc::new(AtomicBool::new(false)),
            profile,
        }
    }

    fn status(&self) -> Value {
        let writable = profile_writable(&self.profile);
        json!({
            "xvnc": self.xvnc_running.load(Ordering::Relaxed),
            "chromium": self.chromium_running.load(Ordering::Relaxed),
            "cdp_pipe": self.cdp_pipe_connected.load(Ordering::Relaxed),
            "profile_writable": writable,
            "healthy": self.xvnc_running.load(Ordering::Relaxed)
                && self.chromium_running.load(Ordering::Relaxed)
                && self.cdp_pipe_connected.load(Ordering::Relaxed)
                && writable
        })
    }
}

pub fn router(state: HealthState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/status", get(status))
        .with_state(state)
}

async fn healthz(State(state): State<HealthState>) -> impl IntoResponse {
    let result = state.status();
    if result["healthy"] == true {
        (StatusCode::OK, Json(result))
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, Json(result))
    }
}

async fn status(State(state): State<HealthState>) -> Json<Value> {
    Json(state.status())
}

pub async fn serve(address: SocketAddr, state: HealthState) -> std::io::Result<()> {
    let listener = tokio::net::TcpListener::bind(address).await?;
    axum::serve(listener, router(state)).await
}

fn profile_writable(path: &std::path::Path) -> bool {
    if std::fs::create_dir_all(path).is_err() {
        return false;
    }
    let probe = path.join(".doghot-health-check");
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(file) => {
            drop(file);
            let _ = std::fs::remove_file(probe);
            true
        }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn health_requires_every_dependency() {
        let state = HealthState::new(
            std::env::temp_dir().join(format!("doghot-health-{}", std::process::id())),
        );
        state.xvnc_running.store(true, Ordering::Relaxed);
        state.chromium_running.store(true, Ordering::Relaxed);
        assert_eq!(state.status()["healthy"], false);
        state.cdp_pipe_connected.store(true, Ordering::Relaxed);
        assert_eq!(state.status()["healthy"], true);
        let _ = std::fs::remove_dir_all(state.profile);
    }

    #[test]
    #[ignore = "requires Xvnc and Chromium from the integration workflow"]
    fn cold_start_and_sigkill_reconnect_cdp() {
        use crate::supervisor::{BrowserSupervisor, ChromiumConfig};
        use doghot_x11::server::{XvncConfig, XvncServer};
        use std::{
            path::PathBuf,
            process::Command,
            thread,
            time::{Duration, Instant},
        };

        let suffix = std::process::id();
        let socket = std::env::temp_dir().join(format!("doghot-{suffix}.sock"));
        let profile = std::env::temp_dir().join(format!("doghot-profile-{suffix}"));
        let xvnc = XvncServer::spawn(&XvncConfig {
            display: ":97".into(),
            socket,
            width: 1280,
            height: 800,
            depth: 24,
        })
        .expect("start Xvnc");
        let mut browser = BrowserSupervisor::new(
            ChromiumConfig {
                binary: PathBuf::from("chromium"),
                profile: profile.clone(),
                display: xvnc.display_name().into(),
                width: 1280,
                height: 800,
                extra_args: Vec::new(),
            },
            None,
        );
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            tokio::time::sleep(Duration::from_millis(500)).await;
            browser.launch().await.expect("cold start Chromium");
            tokio::time::timeout(
                Duration::from_secs(5),
                browser
                    .cdp()
                    .unwrap()
                    .call(None, "Browser.getVersion", serde_json::Value::Null),
            )
            .await
            .expect("CDP pipe connected")
            .expect("CDP version");
        });
        let pid = browser.child_id().unwrap() as libc::pid_t;
        assert_eq!(
            unsafe { libc::kill(pid, libc::SIGKILL) },
            0,
            "kill Chromium"
        );
        let started = Instant::now();
        while browser.is_running() && started.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(50));
        }
        runtime.block_on(async {
            browser
                .restart_after_exit(Instant::now())
                .await
                .expect("restart Chromium");
            tokio::time::timeout(
                Duration::from_secs(5),
                browser
                    .cdp()
                    .unwrap()
                    .call(None, "Browser.getVersion", serde_json::Value::Null),
            )
            .await
            .expect("restarted CDP pipe")
            .expect("restarted CDP version");
        });
        let _ = std::fs::remove_dir_all(profile);
    }
}
