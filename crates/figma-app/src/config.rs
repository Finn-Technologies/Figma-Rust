use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub allow_duplicate_tabs: bool,
    pub mcp_enabled: bool,
    pub mcp_port: u16,
    pub mcp_write_tools: bool,
    pub font_agent_port: u16,
    pub window_width: u32,
    pub window_height: u32,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            allow_duplicate_tabs: false,
            mcp_enabled: true,
            mcp_port: figma_mcp::server::DEFAULT_MCP_PORT,
            mcp_write_tools: true,
            font_agent_port: figma_fonts::server::DEFAULT_FONT_AGENT_PORT,
            window_width: 1440,
            window_height: 920,
        }
    }
}

impl AppConfig {
    pub fn config_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("figma-finnos")
            .join("config.json")
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        let mut cfg = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<AppConfig>(&s).ok())
            .unwrap_or_default();

        if let Ok(v) = std::env::var("FIGMA_MCP_WRITE_TOOLS") {
            cfg.mcp_write_tools = v == "1" || v.eq_ignore_ascii_case("true");
        }
        if let Ok(p) = std::env::var("FIGMA_MCP_PORT").and_then(|s| s.parse::<u16>().map_err(|_| std::env::VarError::NotPresent)) {
            cfg.mcp_port = p;
        }
        cfg
    }

    pub fn save(&self) {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(&path, json);
        }
    }
}
