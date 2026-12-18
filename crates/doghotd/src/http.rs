use axum::{extract::State, http::StatusCode, response::IntoResponse, routing::get, Json, Router};
use serde_json::{json, Value};
use std::{net::SocketAddr, path::PathBuf, sync::{Arc, atomic::{AtomicBool, Ordering}}};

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
    if std::fs::create_dir_all(path).is_err() { return false; }
    let probe = path.join(".doghot-health-check");
    match std::fs::OpenOptions::new().write(true).create_new(true).open(&probe) {
        Ok(file) => { drop(file); let _ = std::fs::remove_file(probe); true }
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn health_requires_every_dependency() {
        let state = HealthState::new(std::env::temp_dir().join(format!("doghot-health-{}", std::process::id())));
        state.xvnc_running.store(true, Ordering::Relaxed);
        state.chromium_running.store(true, Ordering::Relaxed);
        assert_eq!(state.status()["healthy"], false);
        state.cdp_pipe_connected.store(true, Ordering::Relaxed);
        assert_eq!(state.status()["healthy"], true);
        let _ = std::fs::remove_dir_all(state.profile);
    }
}
