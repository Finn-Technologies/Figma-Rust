use crate::bridge::FigmaBridge;
use crate::protocol::{
    tool_error_result, tool_image_result, tool_text_result, JsonRpcRequest, JsonRpcResponse,
    PROTOCOL_VERSION, SERVER_NAME, SERVER_VERSION,
};
use crate::scripts;
use crate::tools::tool_definitions;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tracing::{info, warn};
use uuid::Uuid;

pub const DEFAULT_MCP_PORT: u16 = 3845;
const JS_EVAL_TIMEOUT_MS: u64 = 25_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodeConnectEntry {
    pub node_id: String,
    pub component_name: String,
    pub source: String,
}

#[derive(Clone)]
struct StoredAsset {
    mime_type: &'static str,
    bytes: Vec<u8>,
}

#[derive(Clone)]
pub struct McpState {
    bridge: Arc<dyn FigmaBridge>,
    sessions: Arc<RwLock<HashSet<String>>>,
    sse_clients: Arc<RwLock<HashMap<String, mpsc::UnboundedSender<String>>>>,
    code_connect: Arc<RwLock<HashMap<String, CodeConnectEntry>>>,
    assets: Arc<RwLock<HashMap<String, StoredAsset>>>,
    write_tools_enabled: Arc<AtomicBool>,
    auth_token: Option<String>,
    port: u16,
}

impl McpState {
    pub fn new(bridge: Arc<dyn FigmaBridge>, port: u16, write_tools_enabled: bool) -> Self {
        let auth_token = std::env::var("FIGMA_MCP_TOKEN")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        Self {
            bridge,
            sessions: Arc::new(RwLock::new(HashSet::new())),
            sse_clients: Arc::new(RwLock::new(HashMap::new())),
            code_connect: Arc::new(RwLock::new(HashMap::new())),
            assets: Arc::new(RwLock::new(HashMap::new())),
            write_tools_enabled: Arc::new(AtomicBool::new(write_tools_enabled)),
            auth_token,
            port,
        }
    }

    pub fn set_write_tools_enabled(&self, enabled: bool) {
        self.write_tools_enabled.store(enabled, Ordering::Relaxed);
    }

    pub fn write_tools_enabled(&self) -> bool {
        self.write_tools_enabled.load(Ordering::Relaxed)
    }

    fn is_authorized(&self, headers: &HeaderMap) -> bool {
        let Some(ref expected) = self.auth_token else {
            return true;
        };
        headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .map(|tok| tok == expected)
            .unwrap_or(false)
    }
}

fn is_valid_local_host(headers: &HeaderMap) -> bool {
    let Some(host) = headers.get(header::HOST).and_then(|v| v.to_str().ok()) else {
        return true;
    };
    let hostname = host.split(':').next().unwrap_or(host);
    matches!(hostname, "127.0.0.1" | "localhost" | "[::1]" | "::1")
}

fn with_cors(mut resp: Response) -> Response {
    let h = resp.headers_mut();
    h.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    h.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, POST, DELETE, OPTIONS"),
    );
    h.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("Content-Type, Authorization, Mcp-Session-Id, Accept"),
    );
    h.insert(
        header::ACCESS_CONTROL_EXPOSE_HEADERS,
        HeaderValue::from_static("Mcp-Session-Id"),
    );
    resp
}

async fn handle_options() -> Response {
    with_cors(StatusCode::NO_CONTENT.into_response())
}

async fn handle_health(State(state): State<McpState>) -> Response {
    let tab = state.bridge.active_tab_info().await;
    with_cors(
        (
            StatusCode::OK,
            Json(json!({
                "status": "ok",
                "server": SERVER_NAME,
                "version": SERVER_VERSION,
                "protocolVersion": PROTOCOL_VERSION,
                "port": state.port,
                "writeToolsEnabled": state.write_tools_enabled(),
                "activeTab": tab
            })),
        )
            .into_response(),
    )
}

async fn handle_asset(State(state): State<McpState>, Path(id): Path<String>) -> Response {
    let asset = state.assets.read().unwrap().get(&id).cloned();
    match asset {
        Some(a) => {
            let mut resp = (StatusCode::OK, a.bytes).into_response();
            resp.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static(a.mime_type),
            );
            with_cors(resp)
        }
        None => with_cors((StatusCode::NOT_FOUND, "Asset not found").into_response()),
    }
}

async fn handle_mcp_delete(State(state): State<McpState>, headers: HeaderMap) -> Response {
    if let Some(sid) = headers.get("mcp-session-id").and_then(|v| v.to_str().ok()) {
        state.sessions.write().unwrap().remove(sid);
    }
    with_cors(StatusCode::NO_CONTENT.into_response())
}

async fn handle_mcp_post(
    State(state): State<McpState>,
    headers: HeaderMap,
    Json(req): Json<JsonRpcRequest>,
) -> Response {
    if !is_valid_local_host(&headers) {
        return with_cors((StatusCode::FORBIDDEN, "Forbidden host").into_response());
    }
    if !state.is_authorized(&headers) {
        return with_cors((StatusCode::UNAUTHORIZED, "Unauthorized").into_response());
    }

    let id = req.id.clone();

    // Notifications (no id) return 202 Accepted per MCP Streamable HTTP spec
    if id.is_none() && req.method.starts_with("notifications/") {
        return with_cors(StatusCode::ACCEPTED.into_response());
    }

    let mut new_session_id: Option<String> = None;

    let response = match req.method.as_str() {
        "initialize" => {
            let sid = Uuid::new_v4().to_string();
            state.sessions.write().unwrap().insert(sid.clone());
            new_session_id = Some(sid);
            JsonRpcResponse::ok(
                id,
                json!({
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": {
                        "tools": { "listChanged": true }
                    },
                    "serverInfo": {
                        "name": SERVER_NAME,
                        "version": SERVER_VERSION
                    }
                }),
            )
        }
        "ping" => JsonRpcResponse::ok(id, json!({})),
        "tools/list" => {
            let tools = tool_definitions(state.write_tools_enabled());
            JsonRpcResponse::ok(id, json!({ "tools": tools }))
        }
        "resources/list" => JsonRpcResponse::ok(id, json!({ "resources": [] })),
        "prompts/list" => JsonRpcResponse::ok(id, json!({ "prompts": [] })),
        "tools/call" => {
            let tool_name = req
                .params
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let args = req
                .params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let res = dispatch_tool(&state, tool_name, &args).await;
            JsonRpcResponse::ok(id, res)
        }
        other => JsonRpcResponse::err(id, -32601, format!("Method not found: {}", other)),
    };

    let mut http_resp = (StatusCode::OK, Json(response)).into_response();
    if let Some(sid) = new_session_id {
        if let Ok(val) = HeaderValue::from_str(&sid) {
            http_resp.headers_mut().insert("mcp-session-id", val);
        }
    }
    with_cors(http_resp)
}

async fn dispatch_tool(state: &McpState, name: &str, args: &Value) -> Value {
    match name {
        "whoami" => match state.bridge.eval_js(scripts::whoami_script(), JS_EVAL_TIMEOUT_MS).await {
            Ok(v) => format_eval_json(v),
            Err(e) => tool_error_result(e),
        },
        "get_file_info" => {
            match state
                .bridge
                .eval_js(scripts::file_info_script(), JS_EVAL_TIMEOUT_MS)
                .await
            {
                Ok(v) => format_eval_json(v),
                Err(e) => tool_error_result(e),
            }
        }
        "get_selection" => {
            match state
                .bridge
                .eval_js(scripts::selection_script(), JS_EVAL_TIMEOUT_MS)
                .await
            {
                Ok(v) => format_eval_json(v),
                Err(e) => tool_error_result(e),
            }
        }
        "get_metadata" => {
            let node_id = args.get("nodeId").and_then(|v| v.as_str());
            let depth = args.get("depth").and_then(|v| v.as_u64()).unwrap_or(8) as u32;
            match state
                .bridge
                .eval_js(scripts::metadata_script(node_id, depth), JS_EVAL_TIMEOUT_MS)
                .await
            {
                Ok(v) => {
                    if let Some(err) = v.get("error").and_then(|e| e.as_str()) {
                        tool_error_result(err)
                    } else if let Some(xml) = v.get("xml").and_then(|x| x.as_str()) {
                        tool_text_result(xml)
                    } else {
                        format_eval_json(v)
                    }
                }
                Err(e) => tool_error_result(e),
            }
        }
        "get_design_context" => {
            let node_id = args.get("nodeId").and_then(|v| v.as_str());
            let depth = args.get("depth").and_then(|v| v.as_u64()).unwrap_or(10) as u32;
            match state
                .bridge
                .eval_js(
                    scripts::design_context_script(node_id, depth),
                    JS_EVAL_TIMEOUT_MS,
                )
                .await
            {
                Ok(v) => {
                    if let Some(err) = v.get("error").and_then(|e| e.as_str()) {
                        tool_error_result(err)
                    } else if let Some(markup) = v.get("markup").and_then(|x| x.as_str()) {
                        tool_text_result(markup)
                    } else {
                        format_eval_json(v)
                    }
                }
                Err(e) => tool_error_result(e),
            }
        }
        "get_screenshot" => {
            let node_id = args.get("nodeId").and_then(|v| v.as_str());
            let scale = args.get("scale").and_then(|v| v.as_f64()).unwrap_or(2.0);
            match state
                .bridge
                .eval_js(scripts::screenshot_script(node_id, scale), JS_EVAL_TIMEOUT_MS)
                .await
            {
                Ok(v) => {
                    if let Some(err) = v.get("error").and_then(|e| e.as_str()) {
                        return tool_error_result(err);
                    }
                    let Some(b64) = v.get("base64").and_then(|x| x.as_str()) else {
                        return tool_error_result("Screenshot returned no image data");
                    };
                    let asset_id = Uuid::new_v4().to_string();
                    if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64) {
                        state.assets.write().unwrap().insert(
                            asset_id.clone(),
                            StoredAsset {
                                mime_type: "image/png",
                                bytes,
                            },
                        );
                    }
                    let caption = format!(
                        "Screenshot of {} ({}) — http://127.0.0.1:{}/assets/{}",
                        v.get("name").and_then(|x| x.as_str()).unwrap_or("node"),
                        v.get("nodeId").and_then(|x| x.as_str()).unwrap_or(""),
                        state.port,
                        asset_id
                    );
                    tool_image_result(b64.to_string(), Some(caption))
                }
                Err(e) => tool_error_result(e),
            }
        }
        "get_variable_defs" => {
            let node_id = args.get("nodeId").and_then(|v| v.as_str());
            match state
                .bridge
                .eval_js(scripts::variable_defs_script(node_id), JS_EVAL_TIMEOUT_MS)
                .await
            {
                Ok(v) => format_eval_json(v),
                Err(e) => tool_error_result(e),
            }
        }
        "get_styles" => {
            match state
                .bridge
                .eval_js(scripts::styles_script(), JS_EVAL_TIMEOUT_MS)
                .await
            {
                Ok(v) => format_eval_json(v),
                Err(e) => tool_error_result(e),
            }
        }
        "download_assets" => {
            let node_ids: Vec<String> = args
                .get("nodeIds")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            if node_ids.is_empty() {
                return tool_error_result("Missing required argument: nodeIds (non-empty array)");
            }
            let format = args.get("format").and_then(|v| v.as_str()).unwrap_or("SVG");
            let scale = args.get("scale").and_then(|v| v.as_f64()).unwrap_or(2.0);
            match state
                .bridge
                .eval_js(
                    scripts::download_assets_script(&node_ids, format, scale),
                    JS_EVAL_TIMEOUT_MS,
                )
                .await
            {
                Ok(v) => {
                    if let Some(err) = v.get("error").and_then(|e| e.as_str()) {
                        return tool_error_result(err);
                    }
                    let mut out = Vec::new();
                    if let Some(items) = v.get("assets").and_then(|a| a.as_array()) {
                        for item in items {
                            if let Some(err) = item.get("error").and_then(|e| e.as_str()) {
                                out.push(json!({
                                    "nodeId": item.get("nodeId"),
                                    "error": err
                                }));
                                continue;
                            }
                            if let Some(b64) = item.get("base64").and_then(|x| x.as_str()) {
                                let fmt = item.get("format").and_then(|x| x.as_str()).unwrap_or("SVG");
                                let mime = if fmt == "PNG" { "image/png" } else { "image/svg+xml" };
                                let asset_id = Uuid::new_v4().to_string();
                                if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64) {
                                    state.assets.write().unwrap().insert(
                                        asset_id.clone(),
                                        StoredAsset {
                                            mime_type: mime,
                                            bytes,
                                        },
                                    );
                                }
                                out.push(json!({
                                    "nodeId": item.get("nodeId"),
                                    "name": item.get("name"),
                                    "format": fmt,
                                    "width": item.get("width"),
                                    "height": item.get("height"),
                                    "url": format!("http://127.0.0.1:{}/assets/{}", state.port, asset_id)
                                }));
                            }
                        }
                    }
                    tool_text_result(serde_json::to_string_pretty(&out).unwrap_or_else(|_| "[]".into()))
                }
                Err(e) => tool_error_result(e),
            }
        }
        "get_code_connect_map" => {
            let filter_id = args
                .get("nodeId")
                .and_then(|v| v.as_str())
                .map(scripts::normalize_node_id);
            let map = state.code_connect.read().unwrap();
            let entries: Vec<&CodeConnectEntry> = match filter_id {
                Some(ref id) => map.get(id).into_iter().collect(),
                None => map.values().collect(),
            };
            tool_text_result(serde_json::to_string_pretty(&entries).unwrap_or_else(|_| "[]".into()))
        }
        "add_code_connect_map" => {
            let Some(node_id) = args.get("nodeId").and_then(|v| v.as_str()) else {
                return tool_error_result("Missing required argument: nodeId");
            };
            let Some(component_name) = args.get("componentName").and_then(|v| v.as_str()) else {
                return tool_error_result("Missing required argument: componentName");
            };
            let Some(source) = args.get("source").and_then(|v| v.as_str()) else {
                return tool_error_result("Missing required argument: source");
            };
            let normalized = scripts::normalize_node_id(node_id);
            let entry = CodeConnectEntry {
                node_id: normalized.clone(),
                component_name: component_name.to_string(),
                source: source.to_string(),
            };
            state.code_connect.write().unwrap().insert(normalized, entry.clone());
            tool_text_result(
                serde_json::to_string_pretty(&entry).unwrap_or_else(|_| "{}".into()),
            )
        }
        "use_figma" => {
            if !state.write_tools_enabled() {
                return tool_error_result(
                    "use_figma is disabled. Enable MCP write tools in settings or set FIGMA_MCP_WRITE_TOOLS=1.",
                );
            }
            let Some(code) = args.get("code").and_then(|v| v.as_str()) else {
                return tool_error_result("Missing required argument: code");
            };
            if code.len() > 50_000 {
                return tool_error_result("use_figma code exceeds 50,000 character limit");
            }
            match state
                .bridge
                .eval_js(scripts::use_figma_script(code), 60_000)
                .await
            {
                Ok(v) => {
                    if let Some(err) = v.get("error").and_then(|e| e.as_str()) {
                        let rolled = v
                            .get("rolledBack")
                            .and_then(|b| b.as_bool())
                            .unwrap_or(false);
                        let suffix = if rolled {
                            " (changes rolled back)"
                        } else {
                            ""
                        };
                        tool_error_result(format!("{}{}", err, suffix))
                    } else if let Some(res) = v.get("result").and_then(|r| r.as_str()) {
                        tool_text_result(res)
                    } else {
                        format_eval_json(v)
                    }
                }
                Err(e) => tool_error_result(e),
            }
        }
        other => tool_error_result(format!("Unknown MCP tool: {}", other)),
    }
}

fn format_eval_json(v: Value) -> Value {
    if let Some(err) = v.get("error").and_then(|e| e.as_str()) {
        return tool_error_result(err);
    }
    tool_text_result(serde_json::to_string_pretty(&v).unwrap_or_else(|_| v.to_string()))
}

#[derive(Deserialize)]
struct SseQuery {
    #[serde(rename = "sessionId")]
    session_id: String,
}

struct ChannelStream {
    rx: mpsc::UnboundedReceiver<String>,
}

impl futures_core::Stream for ChannelStream {
    type Item = Result<SseEvent, Infallible>;

    fn poll_next(
        mut self: Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        match self.rx.poll_recv(cx) {
            std::task::Poll::Ready(Some(msg)) => {
                if let Some(ep) = msg.strip_prefix("ENDPOINT:") {
                    std::task::Poll::Ready(Some(Ok(SseEvent::default().event("endpoint").data(ep))))
                } else {
                    std::task::Poll::Ready(Some(Ok(SseEvent::default().event("message").data(msg))))
                }
            }
            std::task::Poll::Ready(None) => std::task::Poll::Ready(None),
            std::task::Poll::Pending => std::task::Poll::Pending,
        }
    }
}

async fn handle_sse_get(State(state): State<McpState>, headers: HeaderMap) -> Response {
    if !is_valid_local_host(&headers) {
        return with_cors((StatusCode::FORBIDDEN, "Forbidden host").into_response());
    }
    if !state.is_authorized(&headers) {
        return with_cors((StatusCode::UNAUTHORIZED, "Unauthorized").into_response());
    }

    let sid = Uuid::new_v4().to_string();
    let (tx, rx) = mpsc::unbounded_channel();
    let _ = tx.send(format!("ENDPOINT:/messages?sessionId={}", sid));
    state.sse_clients.write().unwrap().insert(sid, tx);

    let sse = Sse::new(ChannelStream { rx }).keep_alive(KeepAlive::default());
    with_cors(sse.into_response())
}

async fn handle_sse_messages(
    State(state): State<McpState>,
    headers: HeaderMap,
    Query(query): Query<SseQuery>,
    Json(req): Json<JsonRpcRequest>,
) -> Response {
    if !is_valid_local_host(&headers) {
        return with_cors((StatusCode::FORBIDDEN, "Forbidden host").into_response());
    }
    if !state.is_authorized(&headers) {
        return with_cors((StatusCode::UNAUTHORIZED, "Unauthorized").into_response());
    }

    let tx = state.sse_clients.read().unwrap().get(&query.session_id).cloned();
    let Some(tx) = tx else {
        return with_cors((StatusCode::NOT_FOUND, "Unknown SSE session").into_response());
    };

    if req.id.is_none() && req.method.starts_with("notifications/") {
        return with_cors(StatusCode::ACCEPTED.into_response());
    }

    let id = req.id.clone();
    let response = match req.method.as_str() {
        "initialize" => JsonRpcResponse::ok(
            id,
            json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": { "tools": { "listChanged": true } },
                "serverInfo": { "name": SERVER_NAME, "version": SERVER_VERSION }
            }),
        ),
        "ping" => JsonRpcResponse::ok(id, json!({})),
        "tools/list" => JsonRpcResponse::ok(
            id,
            json!({ "tools": tool_definitions(state.write_tools_enabled()) }),
        ),
        "resources/list" => JsonRpcResponse::ok(id, json!({ "resources": [] })),
        "prompts/list" => JsonRpcResponse::ok(id, json!({ "prompts": [] })),
        "tools/call" => {
            let tool_name = req.params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let args = req.params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            JsonRpcResponse::ok(id, dispatch_tool(&state, tool_name, &args).await)
        }
        other => JsonRpcResponse::err(id, -32601, format!("Method not found: {}", other)),
    };

    if let Ok(payload) = serde_json::to_string(&response) {
        let _ = tx.send(payload);
    }
    with_cors(StatusCode::ACCEPTED.into_response())
}

pub fn build_router(state: McpState) -> Router {
    Router::new()
        .route(
            "/mcp",
            post(handle_mcp_post)
                .delete(handle_mcp_delete)
                .options(handle_options),
        )
        .route("/sse", get(handle_sse_get).options(handle_options))
        .route("/messages", post(handle_sse_messages).options(handle_options))
        .route("/assets/{id}", get(handle_asset).options(handle_options))
        .route("/health", get(handle_health).options(handle_options))
        .with_state(state)
}

pub async fn start_mcp_server(
    bridge: Arc<dyn FigmaBridge>,
    port: u16,
    write_tools_enabled: bool,
) -> std::io::Result<Option<(SocketAddr, McpState)>> {
    if std::env::var("FIGMA_MCP_DISABLED").as_deref() == Ok("1") {
        info!("Built-in MCP server disabled via FIGMA_MCP_DISABLED=1");
        return Ok(None);
    }

    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = match TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            warn!("MCP port {} already in use; skipping built-in MCP server", port);
            return Ok(None);
        }
        Err(e) => return Err(e),
    };

    let bound = listener.local_addr()?;
    let state = McpState::new(bridge, bound.port(), write_tools_enabled);
    let app = build_router(state.clone());
    info!("Figma MCP server listening on http://{}/mcp", bound);

    tokio::spawn(async move {
        if let Err(err) = axum::serve(listener, app).await {
            warn!("MCP server stopped: {}", err);
        }
    });

    Ok(Some((bound, state)))
}
