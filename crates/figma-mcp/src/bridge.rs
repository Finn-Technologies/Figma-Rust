use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::future::Future;
use std::pin::Pin;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TabInfo {
    pub tab_id: String,
    pub title: String,
    pub url: String,
}

/// Bridge from the Rust MCP server into the active Figma WebView.
pub trait FigmaBridge: Send + Sync + 'static {
    /// Evaluates an async JS IIFE inside the active Figma tab and returns its JSON-serialized result.
    fn eval_js(
        &self,
        script: String,
        timeout_ms: u64,
    ) -> Pin<Box<dyn Future<Output = Result<Value, String>> + Send + '_>>;

    /// Returns metadata about the currently active Figma tab.
    fn active_tab_info(&self) -> Pin<Box<dyn Future<Output = TabInfo> + Send + '_>>;
}
