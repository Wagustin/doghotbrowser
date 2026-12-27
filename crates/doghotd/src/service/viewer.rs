//! The only routes meant to be reachable from outside: the viewer behind the
//! remote help door. No agent API and no tokens are accepted here.
use super::handlers::AppState;
use crate::guard::{
    handoff::{LoginError, ViewerConfig},
    passkey::Reply,
};
use axum::{
    extract::{ws::WebSocketUpgrade, Query, Request, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    middleware::{from_fn_with_state, Next},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
    Form, Json, Router,
};
use serde_json::json;
use std::time::{Duration, Instant};

pub(super) fn router(state: AppState) -> Router {
    let api = Router::new()
        .route("/viewer/state", get(door_state))
        .route("/viewer/login", post(login))
        .route("/viewer/done", post(done))
        .route("/viewer/passkey/login", post(key_login))
        .route("/viewer/passkey/register", post(key_register))
        .route("/viewer/approval", get(question).post(answer))
        .route("/vnc", get(vnc))
        .route("/watch", post(watch))
        .route("/control", post(control))
        .route("/release", post(release))
        .with_state(state.clone());
    api.merge(crate::web::router())
        .layer(from_fn_with_state(state, same_site))
}

/// The Host must be the published one, and anything that changes state or opens
/// the screen must come from its own pages.
async fn same_site(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let Some(config) = state.guard.viewer.config() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let screen = request.uri().path() == "/vnc";
    let changes = screen || request.method() != axum::http::Method::GET;
    if let Some(refused) = refusal(request.headers(), changes, config) {
        let why = "Refused: open the exact address you were sent, in a normal browser tab.";
        return (refused, why).into_response();
    }
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert("x-frame-options", HeaderValue::from_static("DENY"));
    headers.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    // Not "no-referrer": with it browsers post forms with "Origin: null".
    headers.insert("referrer-policy", HeaderValue::from_static("same-origin"));
    headers.insert("cache-control", HeaderValue::from_static("no-store"));
    headers.insert(
        "content-security-policy",
        HeaderValue::from_static("frame-ancestors 'none'"),
    );
    response
}

fn refusal(headers: &HeaderMap, changes: bool, config: &ViewerConfig) -> Option<StatusCode> {
    let is = |name, wanted: &str| {
        headers
            .get(name)
            .and_then(|v: &HeaderValue| v.to_str().ok())
            .is_some_and(|v| v.eq_ignore_ascii_case(wanted))
    };
    if !is(header::HOST, config.host()) {
        return Some(StatusCode::MISDIRECTED_REQUEST);
    }
    (changes && !is(header::ORIGIN, &config.url)).then_some(StatusCode::FORBIDDEN)
}

fn session(state: &AppState, headers: &HeaderMap) -> Result<Instant, StatusCode> {
    state
        .guard
        .viewer
        .session(headers)
        .map(|(_, until)| until)
        .ok_or(StatusCode::UNAUTHORIZED)
}

async fn door_state(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let gate = &state.guard.viewer;
    let logged_in = session(&state, &headers).is_ok();
    let reason = if logged_in {
        gate.reason()
    } else {
        String::new()
    };
    let question = (!logged_in).then(|| gate.key_question()).flatten();
    Json(json!({
        "open": gate.is_open(),
        "loggedIn": logged_in,
        "reason": reason,
        "pin": gate.has_pin(),
        "wantsKey": gate.wants_key(),
        "host": gate.key_host(),
        "key": question.map(|(challenge, ids)| json!({"challenge": challenge, "ids": ids})),
        "takesCode": gate.takes_code(),
        "keys": if logged_in { gate.key_ids() } else { Vec::new() },
        "newestKey": logged_in.then(|| gate.newest_key()).flatten(),
        "enroll": gate.enrolment(&headers),
    }))
    .into_response()
}

async fn key_login(State(state): State<AppState>, Json(reply): Json<Reply>) -> Response {
    let result = state.guard.viewer.login_key(&reply);
    state.guard.audit.record(
        "human",
        "viewer_key_login",
        &json!({}),
        result.is_ok(),
        0,
        "",
    );
    match result {
        Ok(sid) => {
            let cookie = state.guard.viewer.cookie(&sid);
            (
                [(header::SET_COOKIE, cookie)],
                Json(json!({"loggedIn": true})),
            )
                .into_response()
        }
        Err(_) => {
            tokio::time::sleep(Duration::from_secs(1)).await;
            StatusCode::UNAUTHORIZED.into_response()
        }
    }
}

async fn key_register(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(reply): Json<Reply>,
) -> Response {
    let result = state.guard.viewer.register_key(&headers, &reply);
    state
        .guard
        .audit
        .record("human", "viewer_key_new", &json!({}), result.is_ok(), 0, "");
    match result {
        Ok(()) => Json(json!({"saved": true})).into_response(),
        Err(why) => (StatusCode::FORBIDDEN, why).into_response(),
    }
}

#[derive(serde::Deserialize)]
struct Code {
    code: String,
    #[serde(default)]
    pin: String,
}

/// A plain form post, so it works in any phone browser.
async fn login(State(state): State<AppState>, Form(form): Form<Code>) -> Response {
    let result = state.guard.viewer.login(&form.code, &form.pin);
    state
        .guard
        .audit
        .record("human", "viewer_login", &json!({}), result.is_ok(), 0, "");
    match result {
        Ok(sid) => {
            let cookie = state.guard.viewer.cookie(&sid);
            ([(header::SET_COOKIE, cookie)], Redirect::to("/")).into_response()
        }
        Err(error) => {
            tokio::time::sleep(Duration::from_secs(1)).await;
            Redirect::to(match error {
                LoginError::Bad => "/?login=failed",
                LoginError::Closed => "/?login=closed",
                LoginError::Locked => "/?login=locked",
            })
            .into_response()
        }
    }
}

#[derive(serde::Deserialize)]
struct Have {
    /// The question the page already shows, so its picture is not sent again.
    have: Option<String>,
}

async fn question(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<Have>,
) -> Response {
    if let Err(status) = session(&state, &headers) {
        return status.into_response();
    }
    let Some(asked) = state.guard.approvals.question() else {
        return Json(json!({"question": null})).into_response();
    };
    let (driver, page, tab) = {
        let live = state.browser.read().await;
        (live.driver.clone(), live.session.clone(), live.tab_mark)
    };
    // Approving would do nothing once the page or the tab is another one.
    let (x, y) = asked.point;
    let load = tokio::time::timeout(Duration::from_secs(2), driver.document(&page, x, y)).await;
    let stale = tab != asked.tab
        || load.is_ok_and(|load| load.ok().flatten().as_ref() != Some(&asked.document));
    let picture = (query.have.as_ref() != Some(&asked.id))
        .then_some(asked.shown.picture)
        .flatten();
    Json(json!({"question": {
        "id": asked.id,
        "origin": asked.origin,
        "detail": asked.shown.detail,
        "address": asked.shown.address,
        "picture": picture,
        "secsLeft": asked.secs_left,
        "stale": stale,
    }}))
    .into_response()
}

#[derive(serde::Deserialize)]
struct Answer {
    id: String,
    approve: bool,
}

async fn answer(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Answer>,
) -> Response {
    if let Err(status) = session(&state, &headers) {
        return status.into_response();
    }
    let done = state.guard.approvals.answer(&body.id, body.approve);
    let what = if body.approve { "approve" } else { "deny" };
    state
        .guard
        .audit
        .record("human", what, &json!({"id": body.id}), done, 0, "viewer");
    let status = if done {
        StatusCode::OK
    } else {
        StatusCode::CONFLICT
    };
    (status, Json(json!({"answered": done}))).into_response()
}

async fn done(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(status) = session(&state, &headers) {
        return status.into_response();
    }
    state.rfb.release_any();
    state.guard.viewer.close();
    state
        .guard
        .audit
        .record("human", "viewer_done", &json!({}), true, 0, "");
    let cookie = state.guard.viewer.cookie("");
    (
        [(header::SET_COOKIE, cookie)],
        Json(json!({"closed": true})),
    )
        .into_response()
}

async fn vnc(
    State(state): State<AppState>,
    headers: HeaderMap,
    websocket: WebSocketUpgrade,
) -> Response {
    let until = match session(&state, &headers) {
        Ok(until) => until,
        Err(status) => return status.into_response(),
    };
    let ended = state.guard.viewer.ended(until);
    if let Err(error) = crate::rest_runtime::wake_and_wait(Duration::from_secs(30)).await {
        return (StatusCode::SERVICE_UNAVAILABLE, error).into_response();
    }
    let (socket, hub) = (state.socket, state.rfb.clone());
    websocket
        .on_upgrade(move |stream| async move {
            let path = socket.to_str().unwrap_or("");
            let _ = crate::vnc::proxy(stream, path, hub.clone(), ended).await;
            // A closed tab must not keep the agent waiting.
            hub.release_any();
        })
        .into_response()
}

async fn watch(State(state): State<AppState>, headers: HeaderMap) -> Response {
    match session(&state, &headers) {
        Ok(_) => Json(json!({"watching": true})).into_response(),
        Err(status) => status.into_response(),
    }
}

async fn control(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(status) = session(&state, &headers) {
        return status.into_response();
    }
    let id = state.rfb.take_or_refresh_control();
    Json(json!({"controller_id": id, "human_in_control": true})).into_response()
}

async fn release(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(status) = session(&state, &headers) {
        return status.into_response();
    }
    let released = state.rfb.release_any();
    Json(json!({"released": released, "human_in_control": false})).into_response()
}
