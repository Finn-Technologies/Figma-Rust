use crate::bridge::UserEvent;
use ksni::menu::{CheckmarkItem, MenuItem, StandardItem};
use ksni::{Tray, TrayMethods};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tao::event_loop::EventLoopProxy;
use tracing::{info, warn};

#[derive(Clone)]
pub struct TrayState {
    pub allow_duplicate_tabs: Arc<AtomicBool>,
    pub mcp_write_tools: Arc<AtomicBool>,
}

struct FigmaTray {
    proxy: EventLoopProxy<UserEvent>,
    state: TrayState,
    mcp_port: u16,
}

impl Tray for FigmaTray {
    fn id(&self) -> String {
        "figma-finnos".to_string()
    }

    fn icon_name(&self) -> String {
        "figma-finnos".to_string()
    }

    fn title(&self) -> String {
        "Figma — FinnOS".to_string()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        let mode = if self.state.mcp_write_tools.load(Ordering::Relaxed) {
            "RW"
        } else {
            "RO"
        };
        ksni::ToolTip {
            icon_name: "figma-finnos".to_string(),
            icon_pixmap: Vec::new(),
            title: "Figma — FinnOS".to_string(),
            description: format!("MCP :{} ({}) • Local Fonts :44950", self.mcp_port, mode),
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.proxy.send_event(UserEvent::ToggleWindowVisibility);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            StandardItem {
                label: "Show / Hide Figma".to_string(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.proxy.send_event(UserEvent::ToggleWindowVisibility);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "New Tab".to_string(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.proxy.send_event(UserEvent::NewTab(None));
                    let _ = this.proxy.send_event(UserEvent::FocusWindow);
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            CheckmarkItem {
                label: "Allow Duplicate Tabs".to_string(),
                checked: self.state.allow_duplicate_tabs.load(Ordering::Relaxed),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.proxy.send_event(UserEvent::ToggleDuplicateTabs);
                }),
                ..Default::default()
            }
            .into(),
            CheckmarkItem {
                label: format!("MCP Write Tools (use_figma) :{}", self.mcp_port),
                checked: self.state.mcp_write_tools.load(Ordering::Relaxed),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.proxy.send_event(UserEvent::ToggleMcpWriteTools);
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Quit Figma".to_string(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.proxy.send_event(UserEvent::Quit);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

pub fn spawn_tray(
    rt: &tokio::runtime::Handle,
    proxy: EventLoopProxy<UserEvent>,
    allow_duplicate_tabs: bool,
    mcp_write_tools: bool,
    mcp_port: u16,
) -> TrayState {
    let state = TrayState {
        allow_duplicate_tabs: Arc::new(AtomicBool::new(allow_duplicate_tabs)),
        mcp_write_tools: Arc::new(AtomicBool::new(mcp_write_tools)),
    };

    let tray = FigmaTray {
        proxy,
        state: state.clone(),
        mcp_port,
    };

    rt.spawn(async move {
        match tray.disable_dbus_name(true).spawn().await {
            Ok(_handle) => {
                info!("System tray (StatusNotifierItem) active");
                std::future::pending::<()>().await;
            }
            Err(err) => {
                warn!("System tray unavailable (non-fatal): {}", err);
            }
        }
    });

    state
}
