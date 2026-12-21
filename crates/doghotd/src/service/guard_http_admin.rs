//! NOCA guard admin routes (`/approve`, `/deny`, `/audit`, `/reset`).
use super::super::handlers::{resp, AppState};
use crate::auth::TokenKind;
use axum::{
    extract::State,
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use serde_json::{json, Value};
use std::time::Instant;

pub(in crate::service) async fn approve_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> impl IntoResponse {
    if !super::super::handlers::resp::origin_allowed(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    resolve_approval(state, headers, body, true)
}

pub(in crate::service) async fn deny_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> impl IntoResponse {
    if !super::super::handlers::resp::origin_allowed(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    resolve_approval(state, headers, body, false)
}

pub(in crate::service) async fn approvals_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let auth = resp::human_auth_header(&headers);
    match state.tokens.authorize_human(auth.as_deref()) {
        Ok(()) => Json(state.guard.approvals.pending()).into_response(),
        Err(403) => StatusCode::FORBIDDEN.into_response(),
        Err(_) => StatusCode::UNAUTHORIZED.into_response(),
    }
}

fn resolve_approval(
    state: AppState,
    headers: HeaderMap,
    body: Value,
    approved: bool,
) -> axum::response::Response {
    let auth = resp::human_auth_header(&headers);
    match state.tokens.authorize_human(auth.as_deref()) {
        Ok(()) => {}
        Err(403) => return StatusCode::FORBIDDEN.into_response(),
        Err(_) => return StatusCode::UNAUTHORIZED.into_response(),
    }
    let id = body["id"].as_str().unwrap_or("");
    let ok = state.guard.approvals.resolve(id, approved);
    state.guard.audit.record(
        "human",
        if approved { "approve" } else { "deny" },
        &body,
        ok,
        0,
        id,
    );
    Json(json!({"resolved": ok, "approved": approved})).into_response()
}

pub(in crate::service) async fn audit_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> impl IntoResponse {
    if !super::super::handlers::resp::origin_allowed(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let auth = resp::human_auth_header(&headers);
    let human = state.tokens.authorize_human(auth.as_deref());
    let agent = state.tokens.authorize(
        headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok()),
    );
    if human.is_ok() || agent == Ok(TokenKind::Agent) {
        return Json(state.guard.audit.recent()).into_response();
    }
    match human {
        Err(403) => StatusCode::FORBIDDEN.into_response(),
        _ => StatusCode::UNAUTHORIZED.into_response(),
    }
}

pub(in crate::service) async fn reset_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> impl IntoResponse {
    if let Err(status) = crate::service::handlers::resp::origin_status(&headers) {
        return status.into_response();
    }
    let auth = resp::human_auth_header(&headers);
    match state.tokens.authorize_human(auth.as_deref()) {
        Ok(()) => {}
        Err(403) => return StatusCode::FORBIDDEN.into_response(),
        Err(_) => return StatusCode::UNAUTHORIZED.into_response(),
    }
    let t0 = Instant::now();
    let res = crate::actions::reset_session(&state.browser, &state.view_cache).await;
    let ms = t0.elapsed().as_millis() as u64;
    state
        .guard
        .audit
        .record("human", "reset", &json!({}), res.is_ok(), ms, "");
    match res {
        Ok(msg) => Json(json!({"ok": true, "message": msg})).into_response(),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"ok": false, "error": err})),
        )
            .into_response(),
    }
}
