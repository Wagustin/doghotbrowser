use axum::{extract::State, http::StatusCode, response::IntoResponse, routing::get, Json, Router};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicI32, Ordering},
        Arc,
    },
};

#[derive(Clone)]
pub struct HealthState {
    pub xvnc_running: Arc<AtomicBool>,
    pub chromium_running: Arc<AtomicBool>,
    pub cdp_pipe_connected: Arc<AtomicBool>,
    pub chromium_pid: Arc<AtomicI32>,
    pub profile: PathBuf,
    pub rfb: Option<crate::rfb::RfbHub>,
    pub guard: Option<Arc<crate::guard::Guard>>,
}

impl HealthState {
    pub fn new(profile: PathBuf) -> Self {
        Self {
            xvnc_running: Arc::new(AtomicBool::new(false)),
            chromium_running: Arc::new(AtomicBool::new(false)),
            cdp_pipe_connected: Arc::new(AtomicBool::new(false)),
            chromium_pid: Arc::new(AtomicI32::new(0)),
            profile,
            rfb: None,
            guard: None,
        }
    }

    pub fn with_rfb(mut self, rfb: crate::rfb::RfbHub) -> Self {
        self.rfb = Some(rfb);
        self
    }

    pub fn with_guard(mut self, guard: Arc<crate::guard::Guard>) -> Self {
        self.guard = Some(guard);
        self
    }

    pub fn status(&self) -> Value {
        let writable = profile_writable(&self.profile);
        let hibernated = crate::rest_runtime::is_hibernated();
        let xvnc = self.xvnc_running.load(Ordering::Relaxed);
        let chromium = self.chromium_running.load(Ordering::Relaxed);
        let cdp_pipe = self.cdp_pipe_connected.load(Ordering::Relaxed);
        let mem = crate::meminfo::snapshot(self.chromium_pid.load(Ordering::Relaxed));
        let idle_ms = crate::rest::unix_now_ms()
            .saturating_sub(crate::rest::activity().0.max(crate::rest::activity().1));
        json!({
            "xvnc": xvnc,
            "chromium": chromium,
            "cdp_pipe": cdp_pipe,
            "rest": {
                "state": crate::rest_runtime::state(),
                "idle_ms": idle_ms,
                "hibernated": hibernated,
                "deep_mode": crate::rest_runtime::deep_mode()
            },
            "memory": {
                "rss_mb": mem.rss_mb,
                "pss_mb": mem.pss_mb,
                "cgroup_mb": mem.cgroup_mb,
                "process_count": mem.process_count
            },
            "profile_writable": writable,
            "human_in_control": self.rfb.as_ref().is_some_and(|r| r.is_human_active()),
            "controller_active": self.rfb.as_ref().is_some_and(|r| r.active_controller().is_some()),
            "approvals": self.guard.as_ref().map(|g| g.approvals.pending()).unwrap_or_default(),
            "healthy": is_healthy(writable, hibernated, xvnc, chromium, cdp_pipe)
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

fn is_healthy(
    writable: bool,
    hibernated: bool,
    xvnc: bool,
    chromium: bool,
    cdp_pipe: bool,
) -> bool {
    writable && (hibernated || (xvnc && chromium && cdp_pipe))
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
        let status = state.status();
        assert!(status["memory"].is_object());
        assert!(status["rest"]["hibernated"].is_boolean());
        assert!(is_healthy(true, true, false, false, false));
        assert!(!is_healthy(false, true, false, false, false));
        assert!(!is_healthy(true, false, false, true, true));
        let _ = std::fs::remove_dir_all(state.profile);
    }
}
