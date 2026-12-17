//! OpenHarmony 6.1+ (OHOS) native Rust backend for Figma-FinnOS.
//!
//! Reuses `figma-fonts` (local font scanner + HTTP agent on :44950) and `figma-mcp`
//! (Streamable HTTP + SSE MCP server on :3845) and bridges them to OpenHarmony's
//! ArkTS / ArkWeb UI via N-API (`libfigma_ohos.so`).

use base64::Engine;
use figma_fonts::FontIndex;
use figma_mcp::bridge::{FigmaBridge, TabInfo};
use figma_mcp::server::McpState;
use serde_json::Value;
use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Duration;
use tokio::sync::oneshot;
use tracing::{info, warn};

/// Callback invoked when the Rust MCP server needs ArkWeb to evaluate JS in the active tab.
pub type JsEvalDispatcher = Arc<dyn Fn(u64, String) + Send + Sync>;

#[derive(Clone)]
pub struct OhosBridge {
    next_id: Arc<AtomicU64>,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>,
    active_tab: Arc<RwLock<TabInfo>>,
    dispatcher: Arc<RwLock<Option<JsEvalDispatcher>>>,
}

impl Default for OhosBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl OhosBridge {
    pub fn new() -> Self {
        Self {
            next_id: Arc::new(AtomicU64::new(1)),
            pending: Arc::new(Mutex::new(HashMap::new())),
            active_tab: Arc::new(RwLock::new(TabInfo::default())),
            dispatcher: Arc::new(RwLock::new(None)),
        }
    }

    pub fn set_dispatcher(&self, dispatcher: JsEvalDispatcher) {
        *self.dispatcher.write().unwrap() = Some(dispatcher);
    }

    pub fn set_active_tab(&self, tab_id: String, title: String, url: String) {
        *self.active_tab.write().unwrap() = TabInfo { tab_id, title, url };
    }

    pub fn resolve_eval(&self, call_id: u64, ok: bool, payload: &str) {
        let Some(tx) = self.pending.lock().unwrap().remove(&call_id) else {
            return;
        };
        let result = if ok {
            serde_json::from_str::<Value>(payload).or_else(|_| Ok(Value::String(payload.to_string())))
        } else {
            Err(payload.to_string())
        };
        let _ = tx.send(result);
    }
}

impl FigmaBridge for OhosBridge {
    fn eval_js(
        &self,
        script: String,
        timeout_ms: u64,
    ) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send + '_>> {
        Box::pin(async move {
            let dispatcher = self.dispatcher.read().unwrap().clone();
            let Some(dispatch) = dispatcher else {
                return Err("ArkWeb JS bridge is not attached yet".to_string());
            };

            let call_id = self.next_id.fetch_add(1, Ordering::Relaxed);
            let (tx, rx) = oneshot::channel();
            self.pending.lock().unwrap().insert(call_id, tx);

            dispatch(call_id, script);

            match tokio::time::timeout(Duration::from_millis(timeout_ms), rx).await {
                Ok(Ok(res)) => res,
                Ok(Err(_)) => Err("ArkWeb eval channel closed".to_string()),
                Err(_) => {
                    self.pending.lock().unwrap().remove(&call_id);
                    Err(format!("ArkWeb MCP script timed out after {}ms", timeout_ms))
                }
            }
        })
    }

    fn active_tab_info(&self) -> Pin<Box<dyn Future<Output = TabInfo> + Send + '_>> {
        Box::pin(async move { self.active_tab.read().unwrap().clone() })
    }
}

pub struct OhosRuntime {
    rt: tokio::runtime::Runtime,
    font_index: FontIndex,
    bridge: OhosBridge,
    mcp_state: Arc<Mutex<Option<McpState>>>,
}

static RUNTIME: OnceLock<OhosRuntime> = OnceLock::new();

impl OhosRuntime {
    pub fn global() -> &'static OhosRuntime {
        RUNTIME.get_or_init(|| {
            let _ = tracing_subscriber::fmt()
                .with_env_filter(
                    tracing_subscriber::EnvFilter::try_from_default_env()
                        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
                )
                .try_init();

            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .worker_threads(2)
                .build()
                .expect("failed to start OHOS tokio runtime");

            Self {
                rt,
                font_index: FontIndex::system_default(),
                bridge: OhosBridge::new(),
                mcp_state: Arc::new(Mutex::new(None)),
            }
        })
    }

    pub fn start_services(&self, mcp_port: u16, font_port: u16, write_tools: bool) {
        let font_index_bg = self.font_index.clone();
        let bridge_bg = Arc::new(self.bridge.clone());
        let mcp_state_bg = self.mcp_state.clone();

        self.rt.spawn(async move {
            let warm_idx = font_index_bg.clone();
            tokio::task::spawn_blocking(move || {
                warm_idx.refresh();
                info!(
                    "OHOS local font index ready ({} font files)",
                    warm_idx.font_count()
                );
            });

            if let Err(e) = figma_fonts::server::start_font_server(font_index_bg, font_port).await {
                warn!("OHOS font server failed: {}", e);
            }
            match figma_mcp::server::start_mcp_server(bridge_bg, mcp_port, write_tools).await {
                Ok(Some((_addr, state))) => {
                    *mcp_state_bg.lock().unwrap() = Some(state);
                }
                Ok(None) => {}
                Err(e) => warn!("OHOS MCP server failed: {}", e),
            }
        });
    }

    pub fn get_desktop_fonts_json(&self) -> String {
        let map = self.font_index.get_desktop_fonts_map();
        serde_json::to_string(&map).unwrap_or_else(|_| "{}".to_string())
    }

    pub fn get_font_file_base64(&self, path: &str) -> Option<String> {
        let pb = PathBuf::from(path);
        if !self.font_index.has_known_font_file(&pb) {
            self.font_index.refresh();
            if !self.font_index.has_known_font_file(&pb) {
                warn!("OHOS getFontFile refused unknown path: {}", path);
                return None;
            }
        }
        std::fs::read(&pb)
            .ok()
            .map(|bytes| base64::engine::general_purpose::STANDARD.encode(bytes))
    }

    pub fn refresh_fonts(&self) -> usize {
        self.font_index.refresh();
        self.font_index.font_count()
    }

    pub fn font_count(&self) -> usize {
        self.font_index.font_count()
    }

    pub fn set_mcp_write_tools(&self, enabled: bool) {
        if let Some(ref state) = *self.mcp_state.lock().unwrap() {
            state.set_write_tools_enabled(enabled);
        }
    }

    pub fn bridge(&self) -> &OhosBridge {
        &self.bridge
    }
}

pub fn normalize_figma_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
        return Some(trimmed.to_string());
    }
    if let Some(rest) = trimmed.strip_prefix("figma://") {
        let clean = rest.trim_start_matches('/');
        return Some(format!("https://www.figma.com/{}", clean));
    }
    None
}

// ── OpenHarmony N-API Exports (compiled with `--features ohos-napi`) ─────────

#[cfg(feature = "ohos-napi")]
mod napi_exports {
    use super::*;
    use napi_derive_ohos::napi;
    use napi_ohos::threadsafe_function::{ThreadsafeFunction, ThreadsafeFunctionCallMode};

    #[napi]
    pub fn start_services(
        mcp_port: u32,
        font_port: u32,
        write_tools: bool,
        on_eval_js: ThreadsafeFunction<(u32, String)>,
    ) {
        let runtime = OhosRuntime::global();
        runtime.bridge().set_dispatcher(Arc::new(move |call_id, script| {
            let _ = on_eval_js.call(
                Ok((call_id as u32, script)),
                ThreadsafeFunctionCallMode::NonBlocking,
            );
        }));
        runtime.start_services(mcp_port as u16, font_port as u16, write_tools);
    }

    #[napi]
    pub fn get_desktop_fonts_json() -> String {
        OhosRuntime::global().get_desktop_fonts_json()
    }

    #[napi]
    pub fn get_font_file_base64(path: String) -> Option<String> {
        OhosRuntime::global().get_font_file_base64(&path)
    }

    #[napi]
    pub fn refresh_fonts() -> u32 {
        OhosRuntime::global().refresh_fonts() as u32
    }

    #[napi]
    pub fn get_font_count() -> u32 {
        OhosRuntime::global().font_count() as u32
    }

    #[napi]
    pub fn set_active_tab(tab_id: String, title: String, url: String) {
        OhosRuntime::global().bridge().set_active_tab(tab_id, title, url);
    }

    #[napi]
    pub fn resolve_mcp_eval(call_id: u32, ok: bool, payload: String) {
        OhosRuntime::global()
            .bridge()
            .resolve_eval(call_id as u64, ok, &payload);
    }

    #[napi]
    pub fn set_mcp_write_tools(enabled: bool) {
        OhosRuntime::global().set_mcp_write_tools(enabled);
    }

    #[napi]
    pub fn normalize_figma_url(raw: String) -> Option<String> {
        super::normalize_figma_url(&raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_figma_deep_links() {
        assert_eq!(
            normalize_figma_url("figma://app_auth/redeem?code=123").as_deref(),
            Some("https://www.figma.com/app_auth/redeem?code=123")
        );
        assert_eq!(
            normalize_figma_url("figma://design/abc/Test").as_deref(),
            Some("https://www.figma.com/design/abc/Test")
        );
    }

    #[test]
    fn runtime_scans_fonts_and_rejects_arbitrary_paths() {
        let rt = OhosRuntime::global();
        let count = rt.refresh_fonts();
        assert!(count > 0);
        assert!(rt.get_font_file_base64("/etc/passwd").is_none());
    }
}
