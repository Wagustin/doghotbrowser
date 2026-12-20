use super::AppState;
use crate::auth::Tokens;
use axum::{
    extract::{ws::WebSocketUpgrade, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde_json::{json, Value};

pub(crate) fn human_auth_header(headers: &HeaderMap) -> Option<String> {
    headers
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
        })
}

pub(super) fn human_cookie_response(headers: &HeaderMap, tokens: &Tokens, body: Value) -> Response {
    let auth = human_auth_header(headers);
    match tokens.authorize_human(auth.as_deref()) {
        Ok(()) => {}
        Err(403) => return StatusCode::FORBIDDEN.into_response(),
        Err(_) => return StatusCode::UNAUTHORIZED.into_response(),
    }
    let mut response = Json(body).into_response();
    if !tokens.human_open() {
        let token = auth
            .as_deref()
            .and_then(|v| v.strip_prefix("Bearer "))
            .unwrap_or("");
        if !token.is_empty() {
            if let Ok(cookie) =
                format!("doghot_human={token}; HttpOnly; SameSite=Strict; Path=/").parse()
            {
                response.headers_mut().insert(header::SET_COOKIE, cookie);
            }
        }
    }
    response
}

pub(in crate::service) async fn vnc_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    websocket: WebSocketUpgrade,
) -> impl IntoResponse {
    let auth = human_auth_header(&headers);
    match state.tokens.authorize_human(auth.as_deref()) {
        Ok(()) => {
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
        Err(403) => StatusCode::FORBIDDEN.into_response(),
        Err(_) => StatusCode::UNAUTHORIZED.into_response(),
    }
}

pub(in crate::service) async fn watch_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> impl IntoResponse {
    human_cookie_response(&headers, &state.tokens, json!({"watching": true}))
}

pub(in crate::service) async fn control_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let auth = human_auth_header(&headers);
    match state.tokens.authorize_human(auth.as_deref()) {
        Ok(()) => {}
        Err(403) => return StatusCode::FORBIDDEN.into_response(),
        Err(_) => return StatusCode::UNAUTHORIZED.into_response(),
    }
    let id = state.rfb.take_or_refresh_control();
    human_cookie_response(
        &headers,
        &state.tokens,
        json!({"controller_id": id, "human_in_control": true}),
    )
}

pub(in crate::service) async fn release_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let auth = human_auth_header(&headers);
    match state.tokens.authorize_human(auth.as_deref()) {
        Ok(()) => {}
        Err(403) => return StatusCode::FORBIDDEN.into_response(),
        Err(_) => return StatusCode::UNAUTHORIZED.into_response(),
    }
    let released = state.rfb.release_any();
    Json(json!({"released": released, "human_in_control": false})).into_response()
}

pub(super) fn tool_text_result(id: Value, text: String) -> Value {
    json!({"jsonrpc":"2.0","id":id,
        "result":{"content":[{"type":"text","text":text}],
        "pending":crate::rest_runtime::pending_json()}})
}

pub(super) fn tool_error_result(id: Value, error: String) -> Value {
    json!({"jsonrpc":"2.0","id":id,
        "result":{"content":[{"type":"text","text":error}],"isError":true,
        "pending":crate::rest_runtime::pending_json()}})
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
