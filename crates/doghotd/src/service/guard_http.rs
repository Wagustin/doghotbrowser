//! Direct HTTP Code Mode endpoints (`/catalog`, `/query`, `/execute`) and NOCA guard routes.
use super::handlers::{resp, AppState};
use crate::auth::TokenKind;
use axum::{
    extract::State,
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use serde_json::{json, Value};
use std::time::Instant;

pub(super) async fn catalog_handler(headers: HeaderMap, State(state): State<AppState>) -> impl IntoResponse {
    let auth = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok());
    if state.tokens.authorize(auth) != Ok(TokenKind::Agent) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    Json(json!({"catalog": crate::code::catalog::search_tools(None)})).into_response()
}

pub(super) async fn query_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> impl IntoResponse {
    direct_code(state, headers, body, true).await
}

pub(super) async fn execute_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> impl IntoResponse {
    direct_code(state, headers, body, false).await
}

async fn direct_code(
    state: AppState,
    headers: HeaderMap,
    body: Value,
    read_only: bool,
) -> axum::response::Response {
    let auth = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok());
    if state.tokens.authorize(auth) != Ok(TokenKind::Agent) {
        return (StatusCode::UNAUTHORIZED, Json(json!({"error": "unauthorized"}))).into_response();
    }
    if state.rfb.is_human_active() {
        return (StatusCode::CONFLICT, Json(json!({"error": "human_in_control"}))).into_response();
    }
    let code = body["code"].as_str().unwrap_or("");
    let tool = if read_only { "query" } else { "execute" };
    let t0 = Instant::now();
    let res = run_code_tool(&state, read_only, code).await;
    let ms = t0.elapsed().as_millis() as u64;
    let note = res.as_ref().err().cloned().unwrap_or_default();
    state.guard.audit.record("http", tool, &body, res.is_ok(), ms, note);
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe {
        libc::malloc_trim(0);
    }
    match res {
        Ok(output) => {
            let parsed = parse_json_result(&output);
            Json(json!({"ok": true, "result": parsed, "ms": ms})).into_response()
        }
        Err(err) => (StatusCode::BAD_REQUEST, Json(json!({"ok": false, "error": err, "ms": ms}))).into_response(),
    }
}

fn parse_json_result(s: &str) -> Value {
    let t = s.trim();
    let looks_json = t.starts_with('{')
        || t.starts_with('[')
        || matches!(t, "true" | "false" | "null")
        || t.as_bytes()
            .first()
            .is_some_and(|b| b.is_ascii_digit() || *b == b'-');
    if looks_json {
        if let Ok(v) = serde_json::from_str::<Value>(t) {
            if !matches!(v, Value::String(_)) {
                return v;
            }
        }
    }
    Value::String(s.to_owned())
}

pub(super) async fn run_code_tool(state: &AppState, read_only: bool, code: &str) -> Result<String, String> {
    if code.trim().is_empty() {
        return Err("code must not be empty".into());
    }
    crate::rest::record_agent_activity();
    crate::rest_runtime::wake_and_wait(std::time::Duration::from_secs(15)).await?;
    let disp = state
        .display
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .ok_or("display unavailable after wake")?;
    let env = crate::code::bridge::BridgeEnv {
        browser: state.browser.clone(),
        display: disp,
        cache: state.view_cache.clone(),
        pace: state.pace,
        vault: state.vault.clone(),
        guard: state.guard.clone(),
        rfb: state.rfb.clone(),
    };
    #[cfg(feature = "code-js")]
    {
        crate::code::js::run_script(env, read_only, code).await
    }
    #[cfg(not(feature = "code-js"))]
    {
        let _ = (env, read_only);
        Err("code-js feature not enabled".into())
    }
}

pub(super) async fn approve_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> impl IntoResponse {
    resolve_approval(state, headers, body, true)
}

pub(super) async fn deny_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> impl IntoResponse {
    resolve_approval(state, headers, body, false)
}

fn resolve_approval(state: AppState, headers: HeaderMap, body: Value, approved: bool) -> axum::response::Response {
    let auth = resp::human_auth_header(&headers);
    match state.tokens.authorize_human(auth.as_deref()) {
        Ok(()) => {}
        Err(403) => return StatusCode::FORBIDDEN.into_response(),
        Err(_) => return StatusCode::UNAUTHORIZED.into_response(),
    }
    let id = body["id"].as_str().unwrap_or("");
    let ok = state.guard.approvals.resolve(id, approved);
    state.guard.audit.record("human", if approved { "approve" } else { "deny" }, &body, ok, 0, id);
    Json(json!({"resolved": ok, "approved": approved})).into_response()
}

pub(super) async fn audit_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let auth = resp::human_auth_header(&headers);
    let human = state.tokens.authorize_human(auth.as_deref());
    let agent = state
        .tokens
        .authorize(headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()));
    if human.is_ok() || agent == Ok(TokenKind::Agent) {
        return Json(state.guard.audit.recent()).into_response();
    }
    match human {
        Err(403) => StatusCode::FORBIDDEN.into_response(),
        _ => StatusCode::UNAUTHORIZED.into_response(),
    }
}

pub(super) async fn reset_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let auth = resp::human_auth_header(&headers);
    match state.tokens.authorize_human(auth.as_deref()) {
        Ok(()) => {}
        Err(403) => return StatusCode::FORBIDDEN.into_response(),
        Err(_) => return StatusCode::UNAUTHORIZED.into_response(),
    }
    let t0 = Instant::now();
    let res = crate::actions::reset_session(&state.browser, &state.view_cache).await;
    let ms = t0.elapsed().as_millis() as u64;
    state.guard.audit.record("human", "reset", &json!({}), res.is_ok(), ms, "");
    match res {
        Ok(msg) => Json(json!({"ok": true, "message": msg})).into_response(),
        Err(err) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"ok": false, "error": err}))).into_response(),
    }
}
