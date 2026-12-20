pub(crate) use super::browser::CdpAdapter;
use crate::{
    actions::{ActionOutput, ViewCache},
    auth::TokenKind,
    auth::Tokens,
    code::ServerMode,
    guard::Guard,
    mcp,
    rfb::RfbHub,
    service::browser::BrowserHandle,
};
use axum::{
    extract::{ws::WebSocketUpgrade, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use doghot_human::Pace;
use serde_json::{json, Value};
use std::{sync::Arc, time::Instant};

pub(crate) type DisplayHandle = Arc<std::sync::Mutex<Option<Arc<doghot_x11::input::Display>>>>;

#[derive(Clone)]
pub(super) struct AppState {
    pub browser: BrowserHandle,
    pub display: DisplayHandle,
    pub view_cache: ViewCache,
    pub pace: Pace,
    pub vault: Arc<crate::vault::Vault>,
    pub guard: Arc<Guard>,
    pub mode: ServerMode,
    pub tokens: Tokens,
    pub rfb: RfbHub,
    pub socket: std::path::PathBuf,
}

pub(super) async fn mcp_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<Value>,
) -> Response {
    let auth = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok());
    if state.tokens.authorize(auth) != Ok(TokenKind::Agent) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"jsonrpc":"2.0","id":request.get("id"),
                "error":{"code":-32001,"message":"unauthorized"}})),
        )
            .into_response();
    }
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    if request.get("id").is_none()
        || request["method"]
            .as_str()
            .is_some_and(|m| m.starts_with("notifications/"))
    {
        return StatusCode::ACCEPTED.into_response();
    }
    if state.rfb.is_human_active() {
        return Json(tool_text_result(id, "human_in_control".into())).into_response();
    }
    if request["method"] != "tools/call" {
        return match mcp::dispatch_with_mode(&request, state.mode) {
            Some(value) => Json(value).into_response(),
            None => StatusCode::ACCEPTED.into_response(),
        };
    }
    let name = request
        .pointer("/params/name")
        .and_then(Value::as_str)
        .unwrap_or("");
    let args = request
        .pointer("/params/arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    if name == "searchTools" {
        let out = crate::code::catalog::search_tools(args["query"].as_str());
        return Json(tool_text_result(id, out)).into_response();
    }
    let t0 = Instant::now();
    if name == "query" || name == "execute" {
        let read_only = name == "query";
        let res = super::guard_http::run_code_tool(&state, read_only, args["code"].as_str().unwrap_or("")).await;
        let ms = t0.elapsed().as_millis() as u64;
        state.guard.audit.record("mcp", name, &args, res.is_ok(), ms, res.as_ref().err().cloned().unwrap_or_default());
        trim_malloc();
        return Json(match res {
            Ok(text) => tool_text_result(id, text),
            Err(err) => tool_error_result(id, err),
        })
        .into_response();
    }
    crate::rest::record_agent_activity();
    if let Err(error) = crate::rest_runtime::wake_and_wait(std::time::Duration::from_secs(15)).await {
        return Json(tool_error_result(id, error)).into_response();
    }
    let (cdp, session) = {
        let live = state.browser.read().await;
        crate::rest_runtime::set_chromium_pid(live.pid as i32);
        (live.cdp.clone(), live.session.clone())
    };
    let Some(disp) = state.display.lock().unwrap_or_else(|e| e.into_inner()).clone() else {
        return Json(tool_error_result(id, "display unavailable after wake".into())).into_response();
    };
    let ctx = crate::actions::ActionCtx {
        cdp: &cdp,
        session: &session,
        browser: &state.browser,
        display: &disp,
        cache: &state.view_cache,
        pace: state.pace,
        vault: &state.vault,
        guard: &state.guard,
    };
    let outcome = crate::actions::run(&ctx, name, &args).await;
    let ms = t0.elapsed().as_millis() as u64;
    state.guard.audit.record("mcp", name, &args, outcome.is_ok(), ms, outcome.as_ref().err().cloned().unwrap_or_default());
    let result = match outcome {
        Ok(ActionOutput::Text(text)) => tool_text_result(id, text),
        Ok(ActionOutput::Image { data_b64, mime_type, summary }) => json!({"jsonrpc":"2.0","id":id,"result":{
            "content":[{"type":"image","data":data_b64,"mimeType":mime_type},{"type":"text","text":summary}],
            "pending":crate::rest_runtime::pending_json()
        }}),
        Err(error) => tool_error_result(id, error),
    };
    if matches!(name, "view" | "run") {
        trim_malloc();
    }
    Json(result).into_response()
}

fn trim_malloc() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe {
        libc::malloc_trim(0);
    }
}

pub(super) async fn vnc_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    websocket: WebSocketUpgrade,
) -> impl IntoResponse {
    let auth = resp::human_auth_header(&headers);
    match state.tokens.authorize_human(auth.as_deref()) {
        Ok(()) => {
            if let Err(err) = crate::rest_runtime::wake_and_wait(std::time::Duration::from_secs(15)).await {
                return (StatusCode::SERVICE_UNAVAILABLE, err).into_response();
            }
            let (socket, hub) = (state.socket, state.rfb.clone());
            websocket
                .on_upgrade(move |stream| async move {
                    let _ = crate::vnc::proxy(stream, socket.to_str().unwrap_or(""), hub).await;
                })
                .into_response()
        }
        Err(403) => StatusCode::FORBIDDEN.into_response(),
        Err(_) => StatusCode::UNAUTHORIZED.into_response(),
    }
}

pub(super) async fn watch_handler(State(state): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    resp::human_cookie_response(&headers, &state.tokens, json!({"watching": true}))
}

pub(super) async fn control_handler(State(state): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    let auth = resp::human_auth_header(&headers);
    match state.tokens.authorize_human(auth.as_deref()) {
        Ok(()) => {}
        Err(403) => return StatusCode::FORBIDDEN.into_response(),
        Err(_) => return StatusCode::UNAUTHORIZED.into_response(),
    }
    let id = state.rfb.take_or_refresh_control();
    resp::human_cookie_response(&headers, &state.tokens, json!({"controller_id": id, "human_in_control": true}))
}

pub(super) async fn release_handler(State(state): State<AppState>, headers: HeaderMap) -> impl IntoResponse {
    let auth = resp::human_auth_header(&headers);
    match state.tokens.authorize_human(auth.as_deref()) {
        Ok(()) => {}
        Err(403) => return StatusCode::FORBIDDEN.into_response(),
        Err(_) => return StatusCode::UNAUTHORIZED.into_response(),
    }
    let released = state.rfb.release_any();
    Json(json!({"released": released, "human_in_control": false})).into_response()
}

#[path = "handlers_resp.rs"]
pub(super) mod resp;
use resp::{tool_error_result, tool_text_result};
