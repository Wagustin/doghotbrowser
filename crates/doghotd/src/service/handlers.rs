pub(crate) use super::browser::CdpAdapter;
use crate::{
    actions::{ActionOutput, ViewCache},
    auth::{TokenKind, Tokens},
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
use std::sync::Arc;

pub(crate) type DisplayHandle = Arc<std::sync::Mutex<Option<Arc<doghot_x11::input::Display>>>>;

#[derive(Clone)]
pub(super) struct AppState {
    pub browser: BrowserHandle,
    pub display: DisplayHandle,
    pub view_cache: ViewCache,
    pub pace: Pace,
    pub vault: Arc<crate::vault::Vault>,
    pub tokens: Tokens,
    pub rfb: RfbHub,
    pub socket: std::path::PathBuf,
}

pub(super) async fn mcp_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<Value>,
) -> Response {
    let auth = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok());
    if state.tokens.authorize(auth) != Ok(TokenKind::Agent) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"jsonrpc":"2.0","id":request.get("id"),
                "error":{"code":-32001,"message":"unauthorized"}})),
        )
            .into_response();
    }
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let notification = request.get("id").is_none()
        || request["method"]
            .as_str()
            .is_some_and(|m| m.starts_with("notifications/"));
    if notification {
        return StatusCode::ACCEPTED.into_response();
    }
    if state.rfb.human_in_control() {
        return Json(tool_text_result(id, "human_in_control".into())).into_response();
    }
    if request["method"] != "tools/call" {
        return match mcp::dispatch(&request) {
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
    crate::rest::record_agent_activity();
    if let Err(error) = crate::rest_runtime::wake_and_wait(std::time::Duration::from_secs(15)).await
    {
        return Json(tool_error_result(id, error)).into_response();
    }
    let (cdp, session) = {
        let live = state.browser.read().await;
        crate::rest_runtime::set_chromium_pid(live.pid as i32);
        (live.cdp.clone(), live.session.clone())
    };
    let disp = state
        .display
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let Some(disp) = disp else {
        return Json(tool_error_result(
            id,
            "display unavailable after wake".into(),
        ))
        .into_response();
    };
    let ctx = crate::actions::ActionCtx {
        cdp: &cdp,
        session: &session,
        browser: &state.browser,
        display: &disp,
        cache: &state.view_cache,
        pace: state.pace,
        vault: &state.vault,
    };
    let result = match crate::actions::run(&ctx, name, &args).await {
        Ok(ActionOutput::Text(text)) => tool_text_result(id, text),
        Ok(ActionOutput::Image {
            data_b64,
            mime_type,
            summary,
        }) => json!({"jsonrpc":"2.0","id":id,"result":{
            "content":[
                {"type":"image","data":data_b64,"mimeType":mime_type},
                {"type":"text","text":summary}
            ],
            "pending":crate::rest_runtime::pending_json()
        }}),
        Err(error) => tool_error_result(id, error),
    };
    let resp = Json(result).into_response();
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    if name == "view" {
        unsafe {
            libc::malloc_trim(0);
        }
    }
    resp
}

pub(super) async fn vnc_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    websocket: WebSocketUpgrade,
) -> impl IntoResponse {
    let auth = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
        .or_else(|| {
            headers
                .get(header::COOKIE)
                .and_then(|v| v.to_str().ok())
                .and_then(|c| {
                    c.split(';')
                        .find_map(|p| p.trim().strip_prefix("doghot_human="))
                })
                .map(|token| format!("Bearer {token}"))
        });
    match state.tokens.authorize(auth.as_deref()) {
        Ok(TokenKind::Human) => {
            if let Err(err) =
                crate::rest_runtime::wake_and_wait(std::time::Duration::from_secs(15)).await
            {
                return (StatusCode::SERVICE_UNAVAILABLE, err).into_response();
            }
            let (socket, hub) = (state.socket, state.rfb.clone());
            websocket
                .on_upgrade(move |stream| async move {
                    let _ = crate::vnc::proxy(stream, socket.to_str().unwrap_or(""), hub).await;
                })
                .into_response()
        }
        Ok(TokenKind::Agent) => StatusCode::FORBIDDEN.into_response(),
        Err(_) => StatusCode::UNAUTHORIZED.into_response(),
    }
}

pub(super) async fn control_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let auth = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok());
    if state.tokens.authorize(auth) != Ok(TokenKind::Human) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match state.rfb.take_control() {
        Ok(id) => {
            let token = auth.and_then(|v| v.strip_prefix("Bearer ")).unwrap_or("");
            let mut response = Json(json!({"controller_id": id})).into_response();
            if let Ok(cookie) =
                format!("doghot_human={token}; HttpOnly; SameSite=Strict; Path=/").parse()
            {
                response.headers_mut().insert(header::SET_COOKIE, cookie);
            }
            response
        }
        Err(_) => StatusCode::CONFLICT.into_response(),
    }
}

#[path = "handlers_resp.rs"]
mod resp;
use resp::{tool_error_result, tool_text_result};
