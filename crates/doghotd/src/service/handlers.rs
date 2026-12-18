use crate::{
    auth::{TokenKind, Tokens},
    mcp,
    rfb::RfbHub,
    service::browser::BrowserHandle,
};
use axum::{
    extract::{ws::WebSocketUpgrade, State},
    response::IntoResponse,
    response::Response,
    Json,
};
use doghot_cdp::CdpClient;
use doghot_view::CdpCall;
use serde_json::{json, Value};
use std::sync::Arc;

#[derive(Clone)]
pub(super) struct AppState {
    pub browser: BrowserHandle,
    pub display: Arc<doghot_x11::input::Display>,
    pub tokens: Tokens,
    pub rfb: RfbHub,
    pub _rest: doghot_proto::Config,
    pub socket: std::path::PathBuf,
}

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

pub(super) async fn mcp_handler(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Json(request): Json<Value>,
) -> Response {
    let authorization = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok());
    if state.tokens.authorize(authorization) != Ok(TokenKind::Agent) {
        return (
            axum::http::StatusCode::UNAUTHORIZED,
            Json(json!({"jsonrpc":"2.0","id":request.get("id"),
            "error":{"code":-32001,"message":"unauthorized"}})),
        )
            .into_response();
    }
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let notification = request.get("id").is_none()
        || request["method"]
            .as_str()
            .is_some_and(|method| method.starts_with("notifications/"));
    if notification {
        return axum::http::StatusCode::ACCEPTED.into_response();
    }
    if state.rfb.human_in_control() {
        return Json(json!({"jsonrpc":"2.0","id":id,
            "result":{"content":[{"type":"text","text":"human_in_control"}]}}))
        .into_response();
    }
    if request["method"] == "tools/call" {
        let name = request
            .pointer("/params/name")
            .and_then(Value::as_str)
            .unwrap_or("");
        let args = request
            .pointer("/params/arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));
        crate::rest::record_agent_activity();
        let (cdp, session) = {
            let live = state.browser.read().await;
            crate::rest_runtime::set_chromium_pid(live.pid as i32);
            (live.cdp.clone(), live.session.clone())
        };
        crate::rest_runtime::wake();
        let result = match crate::actions::run(&cdp, &session, &state.display, name, &args).await {
            Ok(text) => {
                let pending = crate::rest_runtime::pending_json();
                json!({"jsonrpc":"2.0","id":id,
                    "result":{"content":[{"type":"text","text":text}],"pending":pending}})
            }
            Err(error) => tool_error_result(id, error),
        };
        Json(result).into_response()
    } else {
        match mcp::dispatch(&request) {
            Some(value) => Json(value).into_response(),
            None => axum::http::StatusCode::ACCEPTED.into_response(),
        }
    }
}

fn tool_error_result(id: Value, error: String) -> Value {
    json!({"jsonrpc":"2.0","id":id,
        "result":{"content":[{"type":"text","text":error}],"isError":true,
        "pending":crate::rest_runtime::pending_json()}})
}

pub(super) async fn vnc_handler(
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
            let socket = state.socket;
            let hub = state.rfb.clone();
            websocket
                .on_upgrade(move |stream| async move {
                    let _ = crate::vnc::proxy(stream, socket.to_str().unwrap_or(""), hub).await;
                })
                .into_response()
        }
        Ok(TokenKind::Agent) => axum::http::StatusCode::FORBIDDEN.into_response(),
        Err(_) => axum::http::StatusCode::UNAUTHORIZED.into_response(),
    }
}

pub(super) async fn control_handler(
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

#[cfg(test)]
mod tests {
    use super::tool_error_result;
    use serde_json::json;

    #[test]
    fn tool_errors_use_is_error_result() {
        let response = tool_error_result(json!(7), "failed".into());
        assert_eq!(response["id"], 7);
        assert_eq!(response["result"]["isError"], true);
        assert_eq!(response["result"]["content"][0]["text"], "failed");
    }
}
