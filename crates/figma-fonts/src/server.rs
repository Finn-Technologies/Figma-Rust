use crate::FontIndex;
use axum::extract::{Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use std::net::SocketAddr;
use std::path::PathBuf;
use tokio::net::TcpListener;
use tracing::{info, warn};

pub const DEFAULT_FONT_AGENT_PORT: u16 = 44950;

#[derive(Clone)]
struct FontServerState {
    index: FontIndex,
}

#[derive(Deserialize)]
struct FontFileQuery {
    file: Option<String>,
}

fn apply_cors_headers(req_headers: &HeaderMap, resp_headers: &mut HeaderMap) {
    let origin = req_headers
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .filter(|o| o == &"https://www.figma.com" || o.ends_with(".figma.com"))
        .unwrap_or("https://www.figma.com");

    if let Ok(val) = HeaderValue::from_str(origin) {
        resp_headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, val);
    }
    resp_headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, OPTIONS"),
    );
    resp_headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("Content-Type"),
    );
    resp_headers.insert(
        header::HeaderName::from_static("access-control-allow-private-network"),
        HeaderValue::from_static("true"),
    );
    resp_headers.insert(header::VARY, HeaderValue::from_static("Origin"));
}

fn with_cors(req_headers: &HeaderMap, mut resp: Response) -> Response {
    apply_cors_headers(req_headers, resp.headers_mut());
    resp
}

async fn handle_options(headers: HeaderMap) -> Response {
    with_cors(&headers, StatusCode::NO_CONTENT.into_response())
}

async fn handle_version(headers: HeaderMap) -> Response {
    let body = Json(json!({
        "package": "figma-agent-linux",
        "version": 1
    }));
    with_cors(&headers, (StatusCode::OK, body).into_response())
}

async fn handle_font_files(State(state): State<FontServerState>, headers: HeaderMap) -> Response {
    let index = state.index.clone();
    let payload = tokio::task::spawn_blocking(move || index.get_font_files_payload())
        .await
        .ok();

    match payload {
        Some(p) => with_cors(&headers, (StatusCode::OK, Json(p)).into_response()),
        None => with_cors(
            &headers,
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "font scan failed" })),
            )
                .into_response(),
        ),
    }
}

async fn handle_font_file(
    State(state): State<FontServerState>,
    headers: HeaderMap,
    Query(query): Query<FontFileQuery>,
) -> Response {
    let Some(file_str) = query.file.filter(|s| !s.is_empty()) else {
        return with_cors(
            &headers,
            (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": "missing file" })),
            )
                .into_response(),
        );
    };

    let path = PathBuf::from(&file_str);
    let index = state.index.clone();
    let known = tokio::task::spawn_blocking(move || {
        if !index.has_known_font_file(&path) {
            index.refresh();
        }
        index.has_known_font_file(&path)
    })
    .await
    .unwrap_or(false);

    if !known {
        return with_cors(
            &headers,
            (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": "font not found" })),
            )
                .into_response(),
        );
    }

    match tokio::fs::read(&file_str).await {
        Ok(bytes) => {
            let mut resp = (StatusCode::OK, bytes).into_response();
            resp.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/octet-stream"),
            );
            with_cors(&headers, resp)
        }
        Err(_) => with_cors(
            &headers,
            (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": "font not found" })),
            )
                .into_response(),
        ),
    }
}

async fn handle_font_preview(headers: HeaderMap) -> Response {
    with_cors(
        &headers,
        (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "font preview unavailable" })),
        )
            .into_response(),
    )
}

pub fn build_router(index: FontIndex) -> Router {
    let state = FontServerState { index };
    Router::new()
        .route("/figma/version", get(handle_version).options(handle_options))
        .route(
            "/figma/font-files",
            get(handle_font_files).options(handle_options),
        )
        .route(
            "/figma/font-file",
            get(handle_font_file).options(handle_options),
        )
        .route(
            "/figma/font-preview",
            get(handle_font_preview).options(handle_options),
        )
        .with_state(state)
}

/// Starts the built-in Figma local font HTTP helper on `127.0.0.1:44950` (or configured port).
/// Returns Ok(Some(addr)) if bound, Ok(None) if disabled or port already in use by an external agent.
pub async fn start_font_server(index: FontIndex, port: u16) -> std::io::Result<Option<SocketAddr>> {
    if std::env::var("FIGMA_BUILTIN_FONT_AGENT_DISABLED").as_deref() == Ok("1") {
        info!("Built-in font agent disabled via FIGMA_BUILTIN_FONT_AGENT_DISABLED=1");
        return Ok(None);
    }

    // Warm the font cache in a background blocking thread immediately on startup
    let warm_index = index.clone();
    tokio::task::spawn_blocking(move || {
        warm_index.refresh();
        info!(
            "Local font index ready ({} font files)",
            warm_index.font_count()
        );
    });

    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = match TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            warn!(
                "Port {} already in use (external figma-agent-linux running?); skipping built-in font server",
                port
            );
            return Ok(None);
        }
        Err(e) => return Err(e),
    };

    let bound = listener.local_addr()?;
    let app = build_router(index);
    info!("Built-in Figma local font server listening on http://{}", bound);

    tokio::spawn(async move {
        if let Err(err) = axum::serve(listener, app).await {
            warn!("Font server stopped: {}", err);
        }
    });

    Ok(Some(bound))
}
