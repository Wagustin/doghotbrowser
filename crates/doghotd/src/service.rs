use crate::{
    auth::{TokenKind, Tokens},
    http, mcp,
    rfb::RfbHub,
    supervisor::{BrowserSupervisor, ChromiumConfig},
};
use axum::{
    extract::{ws::WebSocketUpgrade, State},
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use doghot_cdp::CdpClient;
use doghot_proto::Config;
use doghot_view::CdpCall;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{path::PathBuf, sync::Arc};

#[derive(Deserialize)]
#[serde(default)]
struct Settings {
    profile: PathBuf,
    chromium: PathBuf,
    display: String,
    socket: PathBuf,
    width: u32,
    height: u32,
    listen: String,
    rest: Config,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            profile: PathBuf::from("/data/profile"),
            chromium: PathBuf::from("chromium"),
            display: ":0".into(),
            socket: PathBuf::from("/run/doghot/rfb.sock"),
            width: 1280,
            height: 800,
            listen: "0.0.0.0:7300".into(),
            rest: Config::default(),
        }
    }
}

pub fn serve(path: &str) -> Result<(), Box<dyn std::error::Error>> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(run(path))
}

async fn run(path: &str) -> Result<(), Box<dyn std::error::Error>> {
    let settings = load(path)?;
    let xvnc = doghot_x11::server::XvncServer::spawn(&doghot_x11::server::XvncConfig {
        display: settings.display.clone(),
        socket: settings.socket.clone(),
        width: settings.width,
        height: settings.height,
        depth: 24,
    })
    .map_err(|error| format!("start Xvnc: {error:?}"))?;
    for _ in 0..50 {
        if let Ok(display) = doghot_x11::input::Display::connect(xvnc.display_name()) {
            drop(display);
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    let display = Arc::new(
        doghot_x11::input::Display::connect(xvnc.display_name())
            .map_err(|e| format!("connect X display: {e:?}"))?,
    );
    let mut browser = BrowserSupervisor::new(
        ChromiumConfig {
            binary: settings.chromium,
            profile: settings.profile.clone(),
            display: settings.display,
            width: settings.width,
            height: settings.height,
            extra_args: Vec::new(),
        },
        None,
    );
    browser.launch().await?;
    let cdp = browser.cdp().ok_or("CDP pipe unavailable")?.clone();
    let targets = cdp.call(None, "Target.getTargets", json!({})).await?;
    let target = targets
        .pointer("/targetInfos")
        .and_then(Value::as_array)
        .and_then(|items| items.iter().find(|item| item["type"] == "page"))
        .and_then(|item| item["targetId"].as_str())
        .ok_or("no browser page target")?;
    let attached = cdp
        .call(
            None,
            "Target.attachToTarget",
            json!({"targetId":target,"flatten":true}),
        )
        .await?;
    let session = attached["sessionId"]
        .as_str()
        .ok_or("target attach returned no session")?
        .to_owned();
    let _browser_pid = browser.child_id().ok_or("Chromium process unavailable")?;
    crate::rest_runtime::start(_browser_pid as i32);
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
    let health = http::HealthState::new(settings.profile);
    health
        .xvnc_running
        .store(true, std::sync::atomic::Ordering::Relaxed);
    health
        .chromium_running
        .store(true, std::sync::atomic::Ordering::Relaxed);
    health
        .cdp_pipe_connected
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let mcp = Router::new()
        .route("/mcp", post(mcp_handler))
        .route("/vnc", get(vnc_handler))
        .route("/control", post(control_handler))
        .with_state(AppState {
            cdp,
            session,
            display,
            tokens: Tokens::new(
                std::env::var("DOGHOT_AGENT_TOKEN").unwrap_or_default(),
                std::env::var("DOGHOT_HUMAN_TOKEN").unwrap_or_default(),
            ),
            rfb: RfbHub::default(),
            _rest: settings.rest,
        });
    let app = http::router(health).merge(mcp).merge(crate::web::router());
    let listener = tokio::net::TcpListener::bind(&settings.listen).await?;
    axum::serve(listener, app).await?;
    drop(xvnc);
    Ok(())
}

#[derive(Clone)]
struct AppState {
    cdp: CdpClient,
    session: String,
    display: Arc<doghot_x11::input::Display>,
    tokens: Tokens,
    rfb: RfbHub,
    _rest: Config,
}

#[derive(Clone)]
pub(crate) struct CdpAdapter(pub(crate) CdpClient, pub(crate) String);

#[async_trait::async_trait]
impl CdpCall for CdpAdapter {
    async fn call(
        &self,
        session: Option<&str>,
        method: &str,
        params: Value,
    ) -> doghot_view::Result<Value> {
        self.0
            .call(session.or(Some(&self.1)), method, params)
            .await
            .map_err(|e| doghot_view::Error::Cdp(e.to_string()))
    }
}

async fn mcp_handler(
    axum::extract::State(state): axum::extract::State<AppState>,
    headers: axum::http::HeaderMap,
    Json(request): Json<Value>,
) -> Json<Value> {
    let authorization = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok());
    if state.tokens.authorize(authorization) != Ok(TokenKind::Agent) {
        return Json(
            json!({"jsonrpc":"2.0","id":request.get("id"),"error":{"code":-32001,"message":"unauthorized"}}),
        );
    }
    if state.rfb.human_in_control() {
        return Json(
            json!({"jsonrpc":"2.0","id":request.get("id"),"result":{"content":[{"type":"text","text":"human_in_control"}]}}),
        );
    }
    if request["method"] == "tools/call" {
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let name = request
            .pointer("/params/name")
            .and_then(Value::as_str)
            .unwrap_or("");
        let args = request
            .pointer("/params/arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
        let result = match crate::actions::run(
            &state.cdp,
            &state.session,
            &state.display,
            name,
            &args,
        )
        .await
        {
            Ok(text) => {
                json!({"jsonrpc":"2.0","id":id,"result":{"content":[{"type":"text","text":text}]}})
            }
            Err(error) => json!({"jsonrpc":"2.0","id":id,"error":{"code":-32000,"message":error}}),
        };
        Json(result)
    } else {
        Json(mcp::dispatch(&request))
    }
}

async fn vnc_handler(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    websocket: WebSocketUpgrade,
) -> impl IntoResponse {
    let authorization = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
        .or_else(|| {
            headers
                .get(axum::http::header::COOKIE)
                .and_then(|value| value.to_str().ok())
                .and_then(|cookie| {
                    cookie
                        .split(';')
                        .find_map(|part| part.trim().strip_prefix("doghot_human="))
                })
                .map(|token| format!("Bearer {token}"))
        });
    match state.tokens.authorize(authorization.as_deref()) {
        Ok(TokenKind::Human) => {
            let socket = std::env::var("DOGHOT_RFB_SOCKET")
                .unwrap_or_else(|_| "/run/doghot/rfb.sock".into());
            let hub = state.rfb.clone();
            websocket
                .on_upgrade(move |stream| async move {
                    let _ = crate::vnc::proxy(stream, &socket, hub).await;
                })
                .into_response()
        }
        Ok(TokenKind::Agent) => axum::http::StatusCode::FORBIDDEN.into_response(),
        Err(_) => axum::http::StatusCode::UNAUTHORIZED.into_response(),
    }
}

async fn control_handler(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
) -> impl IntoResponse {
    let authorization = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok());
    if state.tokens.authorize(authorization) != Ok(TokenKind::Human) {
        return axum::http::StatusCode::UNAUTHORIZED.into_response();
    }
    match state.rfb.take_control() {
        Ok(id) => {
            let token = authorization
                .and_then(|value| value.strip_prefix("Bearer "))
                .unwrap_or("");
            let mut response = Json(json!({"controller_id": id})).into_response();
            if let Ok(cookie) =
                format!("doghot_human={token}; HttpOnly; SameSite=Strict; Path=/").parse()
            {
                response
                    .headers_mut()
                    .insert(axum::http::header::SET_COOKIE, cookie);
            }
            response
        }
        Err(_) => axum::http::StatusCode::CONFLICT.into_response(),
    }
}

fn load(path: &str) -> Result<Settings, Box<dyn std::error::Error>> {
    let mut settings = std::fs::read_to_string(path)
        .ok()
        .map(|raw| toml::from_str::<Settings>(&raw))
        .transpose()?
        .unwrap_or_default();
    if let Ok(value) = std::env::var("DOGHOT_PROFILE") {
        settings.profile = value.into();
    }
    if let Ok(value) = std::env::var("DOGHOT_CHROMIUM") {
        settings.chromium = value.into();
    }
    if let Ok(value) = std::env::var("DOGHOT_DISPLAY") {
        settings.display = value;
    }
    if let Ok(value) = std::env::var("DOGHOT_LISTEN") {
        settings.listen = value;
    }
    Ok(settings)
}
