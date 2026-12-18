use axum::{
    body::Body,
    http::{header, StatusCode},
    response::Response,
    routing::get,
    Router,
};
use std::path::{Component, PathBuf};

pub fn router() -> Router {
    Router::new()
        .route("/", get(index))
        .route("/{*path}", get(asset))
}

async fn index() -> Response {
    file("index.html").await
}

async fn asset(axum::extract::Path(path): axum::extract::Path<String>) -> Response {
    if PathBuf::from(&path)
        .components()
        .any(|part| !matches!(part, Component::Normal(_)))
    {
        return StatusCode::BAD_REQUEST.into_response();
    }
    file(&path).await
}

async fn file(path: &str) -> Response {
    let roots = [
        std::env::var_os("DOGHOT_WEB_DIR").map(PathBuf::from),
        Some(PathBuf::from("/app/web")),
        Some(PathBuf::from("web")),
    ];
    for root in roots.into_iter().flatten() {
        if let Ok(bytes) = tokio::fs::read(root.join(path)).await {
            let content_type = match Path::new(path).extension().and_then(|ext| ext.to_str()) {
                Some("css") => "text/css; charset=utf-8",
                Some("js") => "text/javascript; charset=utf-8",
                Some("svg") => "image/svg+xml",
                Some("png") => "image/png",
                Some("ico") => "image/x-icon",
                _ => "text/html; charset=utf-8",
            };
            return Response::builder()
                .header(header::CONTENT_TYPE, content_type)
                .body(Body::from(bytes))
                .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
        }
    }
    StatusCode::NOT_FOUND.into_response()
}

use axum::response::IntoResponse;
use std::path::Path;
