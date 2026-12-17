use figma_mcp::bridge::{FigmaBridge, TabInfo};
use serde_json::Value;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
use tao::event_loop::EventLoopProxy;
use tokio::sync::oneshot;

#[derive(Debug)]
pub enum UserEvent {
    OpenUrl(String),
    NewTab(Option<String>),
    SelectTab(usize),
    CloseTab(usize),
    ReloadActiveTab,
    GoBack,
    GoForward,
    OpenDevTools,
    RefreshFonts,
    StartAppAuth(String),
    FinishAppAuth(Option<String>),
    OpenExternal(String),
    TriggerBrowserLogin,
    ToggleDuplicateTabs,
    ToggleMcpWriteTools,
    ShowAppMenu,
    DragWindow,
    MinimizeWindow,
    ToggleMaximizeWindow,
    CloseWindow,
    McpEval { call_id: u64, script: String },
    DesktopGetFonts { tab_id: String, call_id: u64 },
    DesktopGetFontFile { tab_id: String, call_id: u64, path: String },
    DesktopFontResult { tab_id: String, call_id: u64, json: String },
    DesktopFontFileResult { tab_id: String, call_id: u64, base64: Option<String> },
    TabTitleChanged { tab_id: String, title: String },
    TabUrlChanged { tab_id: String, url: String },
    FontsIndexed,
    FocusWindow,
    ToggleWindowVisibility,
    Quit,
}

#[derive(Clone)]
pub struct WryBridge {
    proxy: EventLoopProxy<UserEvent>,
    next_id: Arc<AtomicU64>,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>,
    active_tab: Arc<RwLock<TabInfo>>,
}

impl WryBridge {
    pub fn new(proxy: EventLoopProxy<UserEvent>) -> Self {
        Self {
            proxy,
            next_id: Arc::new(AtomicU64::new(1)),
            pending: Arc::new(Mutex::new(HashMap::new())),
            active_tab: Arc::new(RwLock::new(TabInfo::default())),
        }
    }

    pub fn set_active_tab(&self, info: TabInfo) {
        *self.active_tab.write().unwrap() = info;
    }

    pub fn resolve_eval(&self, call_id: u64, result: Result<Value, String>) {
        if let Some(tx) = self.pending.lock().unwrap().remove(&call_id) {
            let _ = tx.send(result);
        }
    }
}

impl FigmaBridge for WryBridge {
    fn eval_js(
        &self,
        script: String,
        timeout_ms: u64,
    ) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send + '_>> {
        Box::pin(async move {
            let call_id = self.next_id.fetch_add(1, Ordering::Relaxed);
            let (tx, rx) = oneshot::channel();
            self.pending.lock().unwrap().insert(call_id, tx);

            if self
                .proxy
                .send_event(UserEvent::McpEval { call_id, script })
                .is_err()
            {
                self.pending.lock().unwrap().remove(&call_id);
                return Err("Application event loop is not running".to_string());
            }

            match tokio::time::timeout(Duration::from_millis(timeout_ms), rx).await {
                Ok(Ok(res)) => res,
                Ok(Err(_)) => Err("MCP evaluation channel closed".to_string()),
                Err(_) => {
                    self.pending.lock().unwrap().remove(&call_id);
                    Err(format!("MCP script timed out after {}ms", timeout_ms))
                }
            }
        })
    }

    fn active_tab_info(&self) -> Pin<Box<dyn Future<Output = TabInfo> + Send + '_>> {
        Box::pin(async move { self.active_tab.read().unwrap().clone() })
    }
}
