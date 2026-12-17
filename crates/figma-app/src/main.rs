mod bridge;
mod config;
mod desktop;
mod tray;

use base64::Engine;
use bridge::{UserEvent, WryBridge};
use config::AppConfig;
use desktop::{
    ensure_desktop_integration, ipc_socket_path, is_auth_redeem_url, normalize_figma_url,
    open_in_default_browser,
};
use figma_fonts::FontIndex;
use figma_mcp::bridge::TabInfo;
use figma_mcp::server::McpState;
use gtk::prelude::*;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::Arc;
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::unix::WindowExtUnix;
use tao::window::{Window, WindowBuilder};
use tracing::{info, warn};
use webkit2gtk::{HardwareAccelerationPolicy, SettingsExt, WebViewExt};
use wry::{WebContext, WebView, WebViewBuilder, WebViewBuilderExtUnix, WebViewExtUnix};

const TAB_BAR_HEIGHT: i32 = 38;
const FIGMA_HOME_URL: &str = "https://www.figma.com/files/recents-and-sharing";
const WIN_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const SHELL_HTML: &str = include_str!("shell_ui.html");

fn is_figma_file_url(url: &str) -> bool {
    url.contains("figma.com/design/")
        || url.contains("figma.com/file/")
        || url.contains("figma.com/board/")
        || url.contains("figma.com/slides/")
        || url.contains("figma.com/deck/")
        || url.contains("figma.com/proto/")
}

fn tab_init_script(is_home_tab: bool) -> String {
    format!(
        r#"(function() {{
  if (window.__finnosInit) return;
  window.__finnosInit = true;
  const IS_HOME_TAB = {is_home_tab};

  function post(obj) {{
    try {{ window.ipc.postMessage(JSON.stringify(obj)); }} catch (e) {{}}
  }}

  function isFilePath(u) {{
    try {{
      const parsed = new URL(u, location.origin);
      return parsed.hostname.endsWith('figma.com') &&
        /^\/(design|file|board|slides|deck|proto)\//.test(parsed.pathname);
    }} catch (e) {{
      return false;
    }}
  }}

  // Pending promises for window.__figmaDesktop.promiseMessage -> Rust IPC
  const pendingDesktop = new Map();
  let nextDesktopCallId = 1;
  window.__finnosResolveDesktop = function(callId, value) {{
    const entry = pendingDesktop.get(callId);
    if (!entry) return;
    pendingDesktop.delete(callId);
    entry.resolve(value);
  }};
  window.__finnosResolveDesktopBytes = function(callId, b64) {{
    const entry = pendingDesktop.get(callId);
    if (!entry) return;
    pendingDesktop.delete(callId);
    if (!b64) {{ entry.resolve(null); return; }}
    try {{
      const bin = atob(b64);
      const len = bin.length;
      const bytes = new Uint8Array(len);
      for (let i = 0; i < len; i++) bytes[i] = bin.charCodeAt(i);
      entry.resolve(bytes.buffer);
    }} catch (e) {{
      entry.resolve(null);
    }}
  }};

  // Expose Figma Desktop API so Figma uses native default-browser login, local fonts & file tab opening
  if (!window.__figmaDesktop) {{
    window.__figmaContent = false;
    window.__figmaDesktop = {{
      version: 111,
      appVersion: '999.0.0',
      fileBrowser: IS_HOME_TAB,
      postMessage: function(name, args) {{
        if (name === 'startAppAuth' && args && typeof args.grantPath === 'string') {{
          post({{ type: 'start_app_auth', grantPath: args.grantPath }});
        }} else if (name === 'finishAppAuth') {{
          post({{ type: 'finish_app_auth', redirectURL: (args && args.redirectURL) || null }});
        }} else if (name === 'openFile' && args) {{
          let url = args.url || '';
          if (!url && args.fileKey) {{
            const kind = args.editorType === 'whiteboard' ? 'board' : args.editorType === 'slides' ? 'slides' : 'design';
            url = 'https://www.figma.com/' + kind + '/' + args.fileKey + '/' + encodeURIComponent(args.title || 'Untitled');
          }}
          if (url) post({{ type: 'open_file_tab', url }});
        }} else if ((name === 'openTab' || name === 'newTab' || name === 'openPrototype') && args) {{
          const u = typeof args === 'string' ? args : (args.url || args.path || '');
          if (u) {{
            const full = u.startsWith('/') ? 'https://www.figma.com' + u : u;
            post({{ type: 'open_file_tab', url: full }});
          }}
        }} else if ((name === 'openExternal' || name === 'openUrl') && args) {{
          const u = typeof args === 'string' ? args : (args.url || '');
          if (u) post({{ type: 'open_external', url: u }});
        }} else if (name === 'setTitle' && args && typeof args.title === 'string') {{
          post({{ type: 'title_changed', title: args.title, url: window.location.href }});
        }}
      }},
      registerCallback: function(_name, _args, _cb) {{
        return function() {{}};
      }},
      promiseMessage: function(name, args) {{
        if (name === 'isSystemDarkMode') return Promise.resolve(true);
        if (name === 'getFonts' || name === 'getModifiedFonts' || name === 'getFontsModifiedAt') {{
          return new Promise((resolve, reject) => {{
            const callId = nextDesktopCallId++;
            pendingDesktop.set(callId, {{ resolve, reject }});
            post({{ type: 'desktop_get_fonts', callId }});
          }});
        }}
        if (name === 'getFontFile') {{
          const path = args && typeof args.path === 'string' ? args.path : '';
          if (!path) return Promise.resolve(null);
          return new Promise((resolve, reject) => {{
            const callId = nextDesktopCallId++;
            pendingDesktop.set(callId, {{ resolve, reject }});
            post({{ type: 'desktop_get_font_file', callId, path }});
          }});
        }}
        return Promise.resolve(null);
      }},
      setMessageHandler: function(_handler) {{}}
    }};
  }}

  // On the Home (File Browser) tab, intercept file opens so they open in a new tab
  if (IS_HOME_TAB) {{
    document.addEventListener('click', function(e) {{
      const a = e.target && e.target.closest ? e.target.closest('a[href]') : null;
      if (a && isFilePath(a.href)) {{
        e.preventDefault();
        e.stopPropagation();
        post({{ type: 'open_file_tab', url: a.href }});
      }}
    }}, true);

    const origPushState = history.pushState.bind(history);
    history.pushState = function(state, title, url) {{
      if (typeof url === 'string' && isFilePath(url)) {{
        const full = new URL(url, location.origin).href;
        post({{ type: 'open_file_tab', url: full }});
        return;
      }}
      return origPushState(state, title, url);
    }};
  }}

  // Event-driven title/URL reporting (zero idle polling)
  let lastTitle = '';
  let lastUrl = '';
  function reportTitle() {{
    const t = (document.title || 'Figma').replace(/\s*[–—-]\s*Figma\s*$/, '').trim() || 'Figma';
    const u = window.location.href;
    if (t !== lastTitle || u !== lastUrl) {{
      lastTitle = t;
      lastUrl = u;
      post({{ type: 'title_changed', title: t, url: u }});
    }}
  }}
  window.addEventListener('DOMContentLoaded', () => {{
    reportTitle();
    const titleEl = document.querySelector('title');
    if (titleEl) {{
      new MutationObserver(reportTitle).observe(titleEl, {{ childList: true, characterData: true, subtree: true }});
    }}
  }});
  window.addEventListener('popstate', reportTitle);
  window.addEventListener('hashchange', reportTitle);

  // Prevent WebKit full-page pinch zoom; forward 2-finger pinch directly to Figma's canvas
  let lastMouseX = window.innerWidth / 2;
  let lastMouseY = window.innerHeight / 2;
  window.addEventListener('pointermove', (e) => {{
    lastMouseX = e.clientX;
    lastMouseY = e.clientY;
  }}, {{ passive: true, capture: true }});

  let lastGestureScale = 1;
  window.addEventListener('gesturestart', (e) => {{
    e.preventDefault();
    lastGestureScale = typeof e.scale === 'number' ? e.scale : 1;
  }}, {{ passive: false, capture: true }});
  window.addEventListener('gesturechange', (e) => {{
    e.preventDefault();
    const scale = typeof e.scale === 'number' && e.scale > 0 ? e.scale : 1;
    const ratio = scale / (lastGestureScale || 1);
    lastGestureScale = scale;
    if (Math.abs(ratio - 1) < 0.0005) return;
    const target = document.elementFromPoint(lastMouseX, lastMouseY) || document.querySelector('canvas') || document.body;
    if (target) {{
      target.dispatchEvent(new WheelEvent('wheel', {{
        bubbles: true,
        cancelable: true,
        ctrlKey: true,
        clientX: lastMouseX,
        clientY: lastMouseY,
        deltaY: -Math.log(ratio) * 180,
        deltaMode: 0
      }}));
    }}
  }}, {{ passive: false, capture: true }});
  window.addEventListener('gestureend', (e) => {{
    e.preventDefault();
    lastGestureScale = 1;
  }}, {{ passive: false, capture: true }});

  // Keyboard shortcuts
  window.addEventListener('keydown', (e) => {{
    if (e.ctrlKey && !e.shiftKey && !e.altKey && e.key.toLowerCase() === 't') {{
      e.preventDefault();
      post({{ type: 'new_tab' }});
    }} else if (e.ctrlKey && !e.shiftKey && !e.altKey && e.key.toLowerCase() === 'w') {{
      e.preventDefault();
      post({{ type: 'close_active_tab' }});
    }} else if (e.ctrlKey && !e.shiftKey && !e.altKey && e.key.toLowerCase() === 'r') {{
      e.preventDefault();
      post({{ type: 'reload' }});
    }} else if (e.key === 'F12' || (e.ctrlKey && e.altKey && e.key.toLowerCase() === 'i')) {{
      e.preventDefault();
      post({{ type: 'devtools' }});
    }} else if (e.ctrlKey && e.key === 'Tab') {{
      e.preventDefault();
      post({{ type: e.shiftKey ? 'prev_tab' : 'next_tab' }});
    }} else if (e.ctrlKey && !e.shiftKey && !e.altKey && e.key >= '1' && e.key <= '9') {{
      e.preventDefault();
      post({{ type: 'select_tab', index: parseInt(e.key, 10) - 1 }});
    }}
  }}, true);

  // MCP evaluation runner called from Rust
  window.__finnosMcpEval = async function(callId, asyncFn) {{
    try {{
      const data = await asyncFn();
      post({{ type: 'mcp_result', id: callId, ok: true, data: data === undefined ? null : data }});
    }} catch (err) {{
      post({{ type: 'mcp_result', id: callId, ok: false, error: (err && err.message) ? err.message : String(err) }});
    }}
  }};
}})();"#,
        is_home_tab = if is_home_tab { "true" } else { "false" }
    )
}

struct FigmaTab {
    id: String,
    title: String,
    url: String,
    container: gtk::Box,
    webview: WebView,
}

fn configure_webkit_performance(webview: &WebView) {
    let wk = webview.webview();
    // Lock WebKit page zoom to 1.0 so Ctrl+/- or gestures never zoom Figma's outer UI
    wk.set_zoom_level(1.0);
    wk.connect_zoom_level_notify(|w| {
        if (w.zoom_level() - 1.0).abs() > 0.001 {
            w.set_zoom_level(1.0);
        }
    });

    // Intercept GDK_TOUCHPAD_PINCH at the GTK3 layer BEFORE WebKitGTK's compositor
    // scales the visual viewport (which zooms/moves Figma's sidebars & toolbars).
    // Forward the pinch delta directly to Figma's WebGL canvas as a ctrl+wheel zoom!
    let last_pinch_scale = std::rc::Rc::new(std::cell::Cell::new(1.0_f64));
    let scale_cell = last_pinch_scale.clone();
    wk.connect_event(move |widget, ev| {
        if ev.event_type() == gtk::gdk::EventType::TouchpadPinch {
            if let Some(pinch) = ev.downcast_ref::<gtk::gdk::EventTouchpadPinch>() {
                let phase = pinch.as_ref().phase;
                let scale = pinch.scale();
                let (x, y) = pinch.position();
                if phase == 0 {
                    // GDK_TOUCHPAD_GESTURE_PHASE_BEGIN
                    scale_cell.set(if scale > 0.0 { scale } else { 1.0 });
                } else if phase == 1 && scale > 0.0 {
                    // GDK_TOUCHPAD_GESTURE_PHASE_UPDATE
                    let prev = scale_cell.get();
                    scale_cell.set(scale);
                    if prev > 0.0 {
                        let ratio = scale / prev;
                        if (ratio - 1.0).abs() > 0.0005 {
                            let delta_y = -ratio.ln() * 260.0;
                            let js = format!(
                                "(function(){{var t=document.elementFromPoint({x},{y})||document.querySelector('canvas');if(t)t.dispatchEvent(new WheelEvent('wheel',{{bubbles:true,cancelable:true,ctrlKey:true,clientX:{x},clientY:{y},deltaY:{dy},deltaMode:0}}));}})();",
                                x = x,
                                y = y,
                                dy = delta_y
                            );
                            widget.evaluate_javascript(&js, None, None, None::<&webkit2gtk::gio::Cancellable>, |_| {});
                        }
                    }
                } else {
                    // END / CANCEL
                    scale_cell.set(1.0);
                }
            }
            return gtk::glib::Propagation::Stop;
        }
        gtk::glib::Propagation::Proceed
    });

    if let Some(settings) = WebViewExt::settings(&wk) {
        settings.set_enable_webgl(true);
        settings.set_enable_smooth_scrolling(true);
        settings.set_hardware_acceleration_policy(HardwareAccelerationPolicy::Always);
        settings.set_javascript_can_access_clipboard(true);
        settings.set_enable_developer_extras(true);
        settings.set_enable_html5_local_storage(true);
        settings.set_enable_html5_database(true);
        settings.set_enable_webaudio(true);
        settings.set_enable_media_stream(true);
        settings.set_enable_page_cache(true);
    }
}

fn try_forward_to_existing_instance(initial_url: Option<&str>) -> bool {
    let sock_path = ipc_socket_path();
    let Ok(mut stream) = UnixStream::connect(&sock_path) else {
        return false;
    };
    let msg = initial_url.unwrap_or("FOCUS");
    let _ = writeln!(stream, "{}", msg);
    true
}

fn spawn_single_instance_listener(proxy: EventLoopProxy<UserEvent>) {
    let sock_path = ipc_socket_path();
    let _ = std::fs::remove_file(&sock_path);
    let Ok(listener) = UnixListener::bind(&sock_path) else {
        warn!("Could not bind single-instance socket at {}", sock_path.display());
        return;
    };
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let reader = BufReader::new(stream);
            if let Some(Ok(line)) = reader.lines().next() {
                let trimmed = line.trim();
                if trimmed == "FOCUS" || trimmed.is_empty() {
                    let _ = proxy.send_event(UserEvent::FocusWindow);
                } else if let Some(url) = normalize_figma_url(trimmed) {
                    let _ = proxy.send_event(UserEvent::OpenUrl(url));
                }
            }
        }
    });
}

fn create_figma_tab(
    stack: &gtk::Stack,
    web_context: &mut WebContext,
    url: &str,
    tab_id: String,
    is_home_tab: bool,
    proxy: EventLoopProxy<UserEvent>,
    bridge: WryBridge,
) -> Result<FigmaTab, wry::Error> {
    let container = gtk::Box::new(gtk::Orientation::Vertical, 0);
    container.set_hexpand(true);
    container.set_vexpand(true);
    stack.add_named(&container, &tab_id);
    container.show();

    let ipc_proxy = proxy.clone();
    let ipc_bridge = bridge.clone();
    let ipc_tab_id = tab_id.clone();
    let nav_proxy = proxy.clone();
    let nav_tab_id = tab_id.clone();
    let new_win_proxy = proxy.clone();

    let webview = WebViewBuilder::with_web_context(web_context)
        .with_url(url)
        .with_user_agent(WIN_USER_AGENT)
        .with_initialization_script(&tab_init_script(is_home_tab))
        .with_devtools(true)
        .with_background_color((30, 30, 30, 255))
        .with_ipc_handler(move |req| {
            let body = req.body();
            let Ok(msg) = serde_json::from_str::<Value>(body) else {
                return;
            };
            match msg.get("type").and_then(|v| v.as_str()) {
                Some("mcp_result") => {
                    if let Some(call_id) = msg.get("id").and_then(|v| v.as_u64()) {
                        let ok = msg.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
                        if ok {
                            let data = msg.get("data").cloned().unwrap_or(Value::Null);
                            ipc_bridge.resolve_eval(call_id, Ok(data));
                        } else {
                            let err = msg
                                .get("error")
                                .and_then(|v| v.as_str())
                                .unwrap_or("Unknown JS error")
                                .to_string();
                            ipc_bridge.resolve_eval(call_id, Err(err));
                        }
                    }
                }
                Some("title_changed") => {
                    if let Some(title) = msg.get("title").and_then(|v| v.as_str()) {
                        let _ = ipc_proxy.send_event(UserEvent::TabTitleChanged {
                            tab_id: ipc_tab_id.clone(),
                            title: title.to_string(),
                        });
                    }
                    if let Some(url) = msg.get("url").and_then(|v| v.as_str()) {
                        let _ = ipc_proxy.send_event(UserEvent::TabUrlChanged {
                            tab_id: ipc_tab_id.clone(),
                            url: url.to_string(),
                        });
                    }
                }
                Some("open_file_tab") => {
                    if let Some(url) = msg.get("url").and_then(|v| v.as_str()) {
                        let _ = ipc_proxy.send_event(UserEvent::OpenUrl(url.to_string()));
                    }
                }
                Some("new_tab") => {
                    let _ = ipc_proxy.send_event(UserEvent::NewTab(None));
                }
                Some("close_active_tab") => {
                    let _ = ipc_proxy.send_event(UserEvent::CloseTab(usize::MAX));
                }
                Some("select_tab") => {
                    if let Some(idx) = msg.get("index").and_then(|v| v.as_u64()) {
                        let _ = ipc_proxy.send_event(UserEvent::SelectTab(idx as usize));
                    }
                }
                Some("next_tab") => {
                    let _ = ipc_proxy.send_event(UserEvent::SelectTab(usize::MAX - 1));
                }
                Some("prev_tab") => {
                    let _ = ipc_proxy.send_event(UserEvent::SelectTab(usize::MAX - 2));
                }
                Some("reload") => {
                    let _ = ipc_proxy.send_event(UserEvent::ReloadActiveTab);
                }
                Some("devtools") => {
                    let _ = ipc_proxy.send_event(UserEvent::OpenDevTools);
                }
                Some("start_app_auth") => {
                    if let Some(grant_path) = msg.get("grantPath").and_then(|v| v.as_str()) {
                        let _ = ipc_proxy.send_event(UserEvent::StartAppAuth(grant_path.to_string()));
                    }
                }
                Some("finish_app_auth") => {
                    let redirect = msg
                        .get("redirectURL")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
                    let _ = ipc_proxy.send_event(UserEvent::FinishAppAuth(redirect));
                }
                Some("open_external") => {
                    if let Some(url) = msg.get("url").and_then(|v| v.as_str()) {
                        let _ = ipc_proxy.send_event(UserEvent::OpenExternal(url.to_string()));
                    }
                }
                Some("desktop_get_fonts") => {
                    if let Some(call_id) = msg.get("callId").and_then(|v| v.as_u64()) {
                        let _ = ipc_proxy.send_event(UserEvent::DesktopGetFonts {
                            tab_id: ipc_tab_id.clone(),
                            call_id,
                        });
                    }
                }
                Some("desktop_get_font_file") => {
                    if let (Some(call_id), Some(path)) = (
                        msg.get("callId").and_then(|v| v.as_u64()),
                        msg.get("path").and_then(|v| v.as_str()),
                    ) {
                        let _ = ipc_proxy.send_event(UserEvent::DesktopGetFontFile {
                            tab_id: ipc_tab_id.clone(),
                            call_id,
                            path: path.to_string(),
                        });
                    }
                }
                _ => {}
            }
        })
        .with_navigation_handler(move |next_url| {
            // If the Home tab tries to navigate directly to a Figma file, open it in a new tab instead
            if is_home_tab && is_figma_file_url(&next_url) {
                let _ = nav_proxy.send_event(UserEvent::OpenUrl(next_url));
                return false;
            }
            let _ = nav_proxy.send_event(UserEvent::TabUrlChanged {
                tab_id: nav_tab_id.clone(),
                url: next_url,
            });
            true
        })
        .with_new_window_req_handler(move |target_url| {
            if target_url.contains("figma.com") {
                let _ = new_win_proxy.send_event(UserEvent::OpenUrl(target_url));
            } else if target_url.starts_with("http://") || target_url.starts_with("https://") {
                let _ = new_win_proxy.send_event(UserEvent::OpenExternal(target_url));
            }
            false
        })
        .build_gtk(&container)?;

    configure_webkit_performance(&webview);

    Ok(FigmaTab {
        id: tab_id,
        title: if is_home_tab {
            "Home".to_string()
        } else {
            "Loading…".to_string()
        },
        url: url.to_string(),
        container,
        webview,
    })
}

fn build_native_app_menu(
    proxy: &EventLoopProxy<UserEvent>,
    cfg: &AppConfig,
    font_count: usize,
) -> gtk::Menu {
    let menu = gtk::Menu::new();

    let add_item = |label: &str, event: UserEvent| {
        let item = gtk::MenuItem::with_label(label);
        let p = proxy.clone();
        let ev = std::cell::RefCell::new(Some(event));
        item.connect_activate(move |_| {
            if let Some(e) = ev.borrow_mut().take() {
                let _ = p.send_event(e);
            }
        });
        menu.append(&item);
    };

    add_item("Back", UserEvent::GoBack);
    add_item("Forward", UserEvent::GoForward);
    add_item("Reload Tab", UserEvent::ReloadActiveTab);
    menu.append(&gtk::SeparatorMenuItem::new());

    add_item("Sign in in Browser", UserEvent::TriggerBrowserLogin);
    menu.append(&gtk::SeparatorMenuItem::new());

    let mcp_info = gtk::MenuItem::with_label(&format!(
        "Copy MCP URL (http://127.0.0.1:{}/mcp)",
        cfg.mcp_port
    ));
    let mcp_url = format!("http://127.0.0.1:{}/mcp", cfg.mcp_port);
    mcp_info.connect_activate(move |_| {
        let cb = gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD);
        cb.set_text(&mcp_url);
    });
    menu.append(&mcp_info);

    let mcp_write = gtk::CheckMenuItem::with_label("MCP Write Tools (use_figma)");
    mcp_write.set_active(cfg.mcp_write_tools);
    {
        let p = proxy.clone();
        mcp_write.connect_toggled(move |_| {
            let _ = p.send_event(UserEvent::ToggleMcpWriteTools);
        });
    }
    menu.append(&mcp_write);

    let fonts_item = gtk::MenuItem::with_label(&format!("Rescan Local Fonts ({} indexed)", font_count));
    {
        let p = proxy.clone();
        fonts_item.connect_activate(move |_| {
            let _ = p.send_event(UserEvent::RefreshFonts);
        });
    }
    menu.append(&fonts_item);

    let dup_item = gtk::CheckMenuItem::with_label("Allow Duplicate Tabs");
    dup_item.set_active(cfg.allow_duplicate_tabs);
    {
        let p = proxy.clone();
        dup_item.connect_toggled(move |_| {
            let _ = p.send_event(UserEvent::ToggleDuplicateTabs);
        });
    }
    menu.append(&dup_item);

    menu.append(&gtk::SeparatorMenuItem::new());
    add_item("Developer Tools (F12)", UserEvent::OpenDevTools);

    menu.show_all();
    menu
}

fn sync_shell_ui(
    shell_webview: &WebView,
    stack: &gtk::Stack,
    tabs: &[FigmaTab],
    active_idx: usize,
    bridge: &WryBridge,
) {
    if let Some(active) = tabs.get(active_idx) {
        stack.set_visible_child_name(&active.id);
        bridge.set_active_tab(TabInfo {
            tab_id: active.id.clone(),
            title: active.title.clone(),
            url: active.url.clone(),
        });
    }

    let tabs_json: Vec<Value> = tabs
        .iter()
        .map(|t| json!({ "id": t.id, "title": t.title }))
        .collect();
    let state = json!({
        "tabs": tabs_json,
        "activeIndex": active_idx,
    });
    let js = format!("if (window.__renderShell) window.__renderShell({});", state);
    let _ = shell_webview.evaluate_script(&js);
}

fn build_gtk_containers(window: &Window) -> (gtk::Box, gtk::Stack) {
    let gtk_win = window.gtk_window();

    // True GTK3 CSD with a 0px titlebar:
    // - Zero separate OS titlebar
    // - Wayland xdg_surface.set_window_geometry() excludes the shadow so split-screen tiling is flush
    // - Native edge/corner resize and compositor-managed shadow on maximize/tile
    let empty_titlebar = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    empty_titlebar.set_size_request(0, 0);
    gtk_win.set_titlebar(Some(&empty_titlebar));

    let provider = gtk::CssProvider::new();
    let css = r#"
        window.csd {
            background-color: #1e1e1e;
        }
        window.csd decoration {
            border-radius: 8px;
            box-shadow: 0 8px 24px rgba(0, 0, 0, 0.32), 0 0 0 1px rgba(0, 0, 0, 0.28);
            margin: 12px;
        }
        window.csd.maximized decoration,
        window.csd.tiled decoration,
        window.csd.tiled-top decoration,
        window.csd.tiled-bottom decoration,
        window.csd.tiled-left decoration,
        window.csd.tiled-right decoration,
        window.csd.fullscreen decoration {
            border-radius: 0;
            box-shadow: none;
            margin: 0;
        }
    "#;
    let _ = provider.load_from_data(css.as_bytes());
    if let Some(screen) = gtk::prelude::GtkWindowExt::screen(gtk_win) {
        gtk::StyleContext::add_provider_for_screen(
            &screen,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }

    let vbox = window
        .default_vbox()
        .expect("tao GTK window must provide default_vbox");

    let tab_bar_box = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    tab_bar_box.set_size_request(-1, TAB_BAR_HEIGHT);
    tab_bar_box.set_hexpand(true);
    tab_bar_box.set_vexpand(false);

    let stack = gtk::Stack::new();
    stack.set_transition_type(gtk::StackTransitionType::None);
    stack.set_hexpand(true);
    stack.set_vexpand(true);

    vbox.pack_start(&tab_bar_box, false, true, 0);
    vbox.pack_start(&stack, true, true, 0);
    tab_bar_box.show();
    stack.show();

    (tab_bar_box, stack)
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let initial_url = std::env::args()
        .skip(1)
        .find_map(|arg| normalize_figma_url(&arg));

    if try_forward_to_existing_instance(initial_url.as_deref()) {
        info!("Forwarded request to existing Figma-FinnOS instance");
        return;
    }

    ensure_desktop_integration();

    let mut cfg = AppConfig::load();
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let bridge = WryBridge::new(proxy.clone());

    spawn_single_instance_listener(proxy.clone());

    // Lightweight 2-thread Tokio runtime for localhost font server, MCP server, and tray
    let font_index = FontIndex::system_default();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()
        .expect("failed to start tokio runtime");

    let tray_state = tray::spawn_tray(
        rt.handle(),
        proxy.clone(),
        cfg.allow_duplicate_tabs,
        cfg.mcp_write_tools,
        cfg.mcp_port,
    );

    let font_port = cfg.font_agent_port;
    let mcp_port = cfg.mcp_port;
    let mcp_write = cfg.mcp_write_tools;
    let mcp_enabled = cfg.mcp_enabled;
    let font_index_bg = font_index.clone();
    let bridge_bg = Arc::new(bridge.clone());
    let font_notify_proxy = proxy.clone();

    let mcp_state: Arc<std::sync::Mutex<Option<McpState>>> = Arc::new(std::sync::Mutex::new(None));
    let mcp_state_bg = mcp_state.clone();

    rt.spawn(async move {
        let warm_idx = font_index_bg.clone();
        let warm_proxy = font_notify_proxy.clone();
        tokio::task::spawn_blocking(move || {
            warm_idx.refresh();
            let _ = warm_proxy.send_event(UserEvent::FontsIndexed);
        });

        if let Err(e) = figma_fonts::server::start_font_server(font_index_bg, font_port).await {
            warn!("Failed to start font server: {}", e);
        }
        if mcp_enabled {
            match figma_mcp::server::start_mcp_server(bridge_bg, mcp_port, mcp_write).await {
                Ok(Some((_addr, state))) => {
                    *mcp_state_bg.lock().unwrap() = Some(state);
                }
                Ok(None) => {}
                Err(e) => warn!("Failed to start MCP server: {}", e),
            }
        }
    });

    // Native GTK3 CSD window (decorations=true + 0px titlebar) gives real Wayland shadows
    // excluded from split-screen geometry, plus native edge resizing
    let window = WindowBuilder::new()
        .with_title("Figma")
        .with_decorations(true)
        .with_inner_size(LogicalSize::new(cfg.window_width, cfg.window_height))
        .build(&event_loop)
        .expect("failed to build main window");

    let (tab_bar_box, content_stack) = build_gtk_containers(&window);

    let data_dir = dirs::data_local_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("figma-finnos")
        .join("webview");
    let _ = std::fs::create_dir_all(&data_dir);
    let mut web_context = WebContext::new(Some(data_dir));

    // Integrated 38px official-style tab bar + window controls
    let shell_proxy = proxy.clone();
    let shell_webview = WebViewBuilder::new()
        .with_html(SHELL_HTML)
        .with_background_color((30, 30, 30, 255))
        .with_ipc_handler(move |req| {
            let Ok(msg) = serde_json::from_str::<Value>(req.body()) else {
                return;
            };
            match msg.get("type").and_then(|v| v.as_str()) {
                Some("new_tab") => {
                    let _ = shell_proxy.send_event(UserEvent::NewTab(None));
                }
                Some("select_tab") => {
                    if let Some(idx) = msg.get("index").and_then(|v| v.as_u64()) {
                        let _ = shell_proxy.send_event(UserEvent::SelectTab(idx as usize));
                    }
                }
                Some("close_tab") => {
                    if let Some(idx) = msg.get("index").and_then(|v| v.as_u64()) {
                        let _ = shell_proxy.send_event(UserEvent::CloseTab(idx as usize));
                    }
                }
                Some("show_menu") => {
                    let _ = shell_proxy.send_event(UserEvent::ShowAppMenu);
                }
                Some("drag_window") => {
                    let _ = shell_proxy.send_event(UserEvent::DragWindow);
                }
                Some("win_min") => {
                    let _ = shell_proxy.send_event(UserEvent::MinimizeWindow);
                }
                Some("win_max") => {
                    let _ = shell_proxy.send_event(UserEvent::ToggleMaximizeWindow);
                }
                Some("win_close") => {
                    let _ = shell_proxy.send_event(UserEvent::CloseWindow);
                }
                _ => {}
            }
        })
        .build_gtk(&tab_bar_box)
        .expect("failed to create tab bar webview");

    // Tab 0 is always the pinned Home / File Browser tab
    let home_tab = create_figma_tab(
        &content_stack,
        &mut web_context,
        FIGMA_HOME_URL,
        "tab-home".to_string(),
        true,
        proxy.clone(),
        bridge.clone(),
    )
    .expect("failed to create Home tab");

    let mut next_tab_num: usize = 1;
    let mut tabs: Vec<FigmaTab> = vec![home_tab];
    let mut active_idx: usize = 0;
    let mut _active_menu: Option<gtk::Menu> = None;

    // If launched with a direct file/deep-link URL, open it in tab 1
    if let Some(url) = initial_url {
        if is_auth_redeem_url(&url) {
            let _ = tabs[0].webview.load_url(&url);
            tabs[0].url = url;
        } else if is_figma_file_url(&url) {
            if let Ok(tab) = create_figma_tab(
                &content_stack,
                &mut web_context,
                &url,
                format!("tab-{}", next_tab_num),
                false,
                proxy.clone(),
                bridge.clone(),
            ) {
                next_tab_num += 1;
                tabs.push(tab);
                active_idx = 1;
            }
        }
    }

    sync_shell_ui(&shell_webview, &content_stack, &tabs, active_idx, &bridge);

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                let sz = window.inner_size().to_logical::<u32>(window.scale_factor());
                cfg.window_width = sz.width.max(800);
                cfg.window_height = sz.height.max(600);
                cfg.save();
                let _ = std::fs::remove_file(ipc_socket_path());
                *control_flow = ControlFlow::Exit;
            }
            Event::UserEvent(user_event) => match user_event {
                UserEvent::Quit | UserEvent::CloseWindow => {
                    let sz = window.inner_size().to_logical::<u32>(window.scale_factor());
                    cfg.window_width = sz.width.max(800);
                    cfg.window_height = sz.height.max(600);
                    cfg.save();
                    let _ = std::fs::remove_file(ipc_socket_path());
                    *control_flow = ControlFlow::Exit;
                }
                UserEvent::DragWindow => {
                    let _ = window.drag_window();
                }
                UserEvent::MinimizeWindow => {
                    window.set_minimized(true);
                }
                UserEvent::ToggleMaximizeWindow => {
                    window.set_maximized(!window.is_maximized());
                }
                UserEvent::ShowAppMenu => {
                    let menu = build_native_app_menu(&proxy, &cfg, font_index.font_count());
                    menu.popup_at_widget(
                        &tab_bar_box,
                        gtk::gdk::Gravity::SouthEast,
                        gtk::gdk::Gravity::NorthEast,
                        None,
                    );
                    _active_menu = Some(menu);
                }
                UserEvent::ToggleWindowVisibility => {
                    if window.is_visible() {
                        window.set_visible(false);
                    } else {
                        window.set_visible(true);
                        window.set_focus();
                    }
                }
                UserEvent::FocusWindow => {
                    window.set_visible(true);
                    window.set_focus();
                }
                UserEvent::FontsIndexed => {}
                UserEvent::OpenUrl(url) => {
                    window.set_visible(true);
                    window.set_focus();
                    if is_auth_redeem_url(&url) {
                        if let Some(tab) = tabs.get_mut(active_idx) {
                            info!("Completing browser OAuth redeem in active tab");
                            let _ = tab.webview.load_url(&url);
                            tab.url = url;
                            sync_shell_ui(&shell_webview, &content_stack, &tabs, active_idx, &bridge);
                            return;
                        }
                    }
                    if !cfg.allow_duplicate_tabs {
                        if let Some(existing_idx) = tabs
                            .iter()
                            .enumerate()
                            .skip(1)
                            .find(|(_, t)| t.url == url)
                            .map(|(i, _)| i)
                        {
                            active_idx = existing_idx;
                            sync_shell_ui(&shell_webview, &content_stack, &tabs, active_idx, &bridge);
                            return;
                        }
                    }
                    let id = format!("tab-{}", next_tab_num);
                    next_tab_num += 1;
                    if let Ok(tab) = create_figma_tab(
                        &content_stack,
                        &mut web_context,
                        &url,
                        id,
                        false,
                        proxy.clone(),
                        bridge.clone(),
                    ) {
                        tabs.push(tab);
                        active_idx = tabs.len() - 1;
                        sync_shell_ui(&shell_webview, &content_stack, &tabs, active_idx, &bridge);
                    }
                }
                UserEvent::NewTab(opt_url) => {
                    let url = opt_url.unwrap_or_else(|| FIGMA_HOME_URL.to_string());
                    let id = format!("tab-{}", next_tab_num);
                    next_tab_num += 1;
                    if let Ok(tab) = create_figma_tab(
                        &content_stack,
                        &mut web_context,
                        &url,
                        id,
                        false,
                        proxy.clone(),
                        bridge.clone(),
                    ) {
                        tabs.push(tab);
                        active_idx = tabs.len() - 1;
                        sync_shell_ui(&shell_webview, &content_stack, &tabs, active_idx, &bridge);
                    }
                }
                UserEvent::SelectTab(idx) => {
                    if tabs.is_empty() {
                        return;
                    }
                    if idx == usize::MAX - 1 {
                        active_idx = (active_idx + 1) % tabs.len();
                    } else if idx == usize::MAX - 2 {
                        active_idx = if active_idx == 0 {
                            tabs.len() - 1
                        } else {
                            active_idx - 1
                        };
                    } else if idx < tabs.len() {
                        active_idx = idx;
                    }
                    sync_shell_ui(&shell_webview, &content_stack, &tabs, active_idx, &bridge);
                }
                UserEvent::CloseTab(idx) => {
                    let target = if idx == usize::MAX { active_idx } else { idx };
                    // Never close the pinned Home tab (index 0)
                    if target == 0 || target >= tabs.len() {
                        return;
                    }
                    let removed = tabs.remove(target);
                    content_stack.remove(&removed.container);
                    drop(removed);
                    if active_idx >= tabs.len() {
                        active_idx = tabs.len() - 1;
                    }
                    sync_shell_ui(&shell_webview, &content_stack, &tabs, active_idx, &bridge);
                }
                UserEvent::ReloadActiveTab => {
                    if let Some(tab) = tabs.get(active_idx) {
                        let _ = tab.webview.evaluate_script("window.location.reload()");
                    }
                }
                UserEvent::GoBack => {
                    if let Some(tab) = tabs.get(active_idx) {
                        let _ = tab.webview.evaluate_script("window.history.back()");
                    }
                }
                UserEvent::GoForward => {
                    if let Some(tab) = tabs.get(active_idx) {
                        let _ = tab.webview.evaluate_script("window.history.forward()");
                    }
                }
                UserEvent::RefreshFonts => {
                    let idx_bg = font_index.clone();
                    let p_bg = proxy.clone();
                    rt.spawn(async move {
                        tokio::task::spawn_blocking(move || {
                            idx_bg.refresh();
                            let _ = p_bg.send_event(UserEvent::FontsIndexed);
                        });
                    });
                }
                UserEvent::StartAppAuth(grant_path) => {
                    if grant_path.starts_with('/') {
                        let auth_url = format!(
                            "https://www.figma.com{}?desktop_protocol=figma",
                            grant_path
                        );
                        open_in_default_browser(&auth_url);
                    }
                }
                UserEvent::FinishAppAuth(redirect_url) => {
                    window.set_visible(true);
                    window.set_focus();
                    if let Some(path) = redirect_url.filter(|s| s.starts_with('/')) {
                        let full = format!("https://www.figma.com{}", path);
                        if let Some(tab) = tabs.get_mut(active_idx) {
                            let _ = tab.webview.load_url(&full);
                            tab.url = full;
                            sync_shell_ui(&shell_webview, &content_stack, &tabs, active_idx, &bridge);
                        }
                    }
                }
                UserEvent::OpenExternal(url) => {
                    if url.starts_with("http://") || url.starts_with("https://") {
                        open_in_default_browser(&url);
                    }
                }
                UserEvent::TriggerBrowserLogin => {
                    if let Some(tab) = tabs.get(active_idx) {
                        let _ = tab.webview.evaluate_script(
                            r#"(function() {
                              const btns = Array.from(document.querySelectorAll('button, a'));
                              const target = btns.find(b => /browser/i.test(b.textContent || ''));
                              if (target) { target.click(); return; }
                              if (!location.pathname.includes('/login')) {
                                location.href = 'https://www.figma.com/login?is_not_gen_0=true';
                              }
                            })();"#,
                        );
                    }
                }
                UserEvent::OpenDevTools => {
                    if let Some(tab) = tabs.get(active_idx) {
                        tab.webview.open_devtools();
                    }
                }
                UserEvent::ToggleDuplicateTabs => {
                    cfg.allow_duplicate_tabs = !cfg.allow_duplicate_tabs;
                    cfg.save();
                    tray_state
                        .allow_duplicate_tabs
                        .store(cfg.allow_duplicate_tabs, std::sync::atomic::Ordering::Relaxed);
                }
                UserEvent::ToggleMcpWriteTools => {
                    cfg.mcp_write_tools = !cfg.mcp_write_tools;
                    cfg.save();
                    tray_state
                        .mcp_write_tools
                        .store(cfg.mcp_write_tools, std::sync::atomic::Ordering::Relaxed);
                    if let Some(ref state) = *mcp_state.lock().unwrap() {
                        state.set_write_tools_enabled(cfg.mcp_write_tools);
                    }
                }
                UserEvent::TabTitleChanged { tab_id, title } => {
                    if let Some(tab) = tabs.iter_mut().find(|t| t.id == tab_id) {
                        if tab.title != title {
                            tab.title = title;
                            sync_shell_ui(&shell_webview, &content_stack, &tabs, active_idx, &bridge);
                        }
                    }
                }
                UserEvent::TabUrlChanged { tab_id, url } => {
                    if let Some(idx) = tabs.iter().position(|t| t.id == tab_id) {
                        if tabs[idx].url != url {
                            tabs[idx].url = url;
                            if idx == active_idx {
                                bridge.set_active_tab(TabInfo {
                                    tab_id: tabs[idx].id.clone(),
                                    title: tabs[idx].title.clone(),
                                    url: tabs[idx].url.clone(),
                                });
                            }
                        }
                    }
                }
                UserEvent::DesktopGetFonts { tab_id, call_id } => {
                    let idx_bg = font_index.clone();
                    let p_bg = proxy.clone();
                    rt.spawn(async move {
                        let json = tokio::task::spawn_blocking(move || {
                            let map = idx_bg.get_desktop_fonts_map();
                            serde_json::to_string(&map).unwrap_or_else(|_| "{}".to_string())
                        })
                        .await
                        .unwrap_or_else(|_| "{}".to_string());
                        let _ = p_bg.send_event(UserEvent::DesktopFontResult {
                            tab_id,
                            call_id,
                            json,
                        });
                    });
                }
                UserEvent::DesktopFontResult {
                    tab_id,
                    call_id,
                    json,
                } => {
                    if let Some(tab) = tabs.iter().find(|t| t.id == tab_id) {
                        let js = format!(
                            "if (window.__finnosResolveDesktop) window.__finnosResolveDesktop({}, {});",
                            call_id, json
                        );
                        let _ = tab.webview.evaluate_script(&js);
                    }
                }
                UserEvent::DesktopGetFontFile {
                    tab_id,
                    call_id,
                    path,
                } => {
                    let idx_bg = font_index.clone();
                    let p_bg = proxy.clone();
                    rt.spawn(async move {
                        let path_buf = std::path::PathBuf::from(&path);
                        let allowed = tokio::task::spawn_blocking(move || {
                            if !idx_bg.has_known_font_file(&path_buf) {
                                idx_bg.refresh();
                            }
                            idx_bg.has_known_font_file(&path_buf)
                        })
                        .await
                        .unwrap_or(false);

                        let base64 = if allowed {
                            tokio::fs::read(&path)
                                .await
                                .ok()
                                .map(|b| base64::engine::general_purpose::STANDARD.encode(b))
                        } else {
                            warn!("Refused getFontFile for unknown path: {}", path);
                            None
                        };

                        let _ = p_bg.send_event(UserEvent::DesktopFontFileResult {
                            tab_id,
                            call_id,
                            base64,
                        });
                    });
                }
                UserEvent::DesktopFontFileResult {
                    tab_id,
                    call_id,
                    base64,
                } => {
                    if let Some(tab) = tabs.iter().find(|t| t.id == tab_id) {
                        let arg = match base64 {
                            Some(b64) => format!("\"{}\"", b64),
                            None => "null".to_string(),
                        };
                        let js = format!(
                            "if (window.__finnosResolveDesktopBytes) window.__finnosResolveDesktopBytes({}, {});",
                            call_id, arg
                        );
                        let _ = tab.webview.evaluate_script(&js);
                    }
                }
                UserEvent::McpEval { call_id, script } => {
                    let Some(tab) = tabs.get(active_idx) else {
                        bridge.resolve_eval(call_id, Err("No active Figma tab".to_string()));
                        return;
                    };
                    let wrapped = format!(
                        "if (window.__finnosMcpEval) {{ window.__finnosMcpEval({}, async function() {{ return await ({}); }}); }} else {{ window.ipc.postMessage(JSON.stringify({{ type: 'mcp_result', id: {}, ok: false, error: 'Tab bridge not initialized yet' }})); }}",
                        call_id, script, call_id
                    );
                    if let Err(err) = tab.webview.evaluate_script(&wrapped) {
                        bridge.resolve_eval(call_id, Err(format!("evaluate_script failed: {}", err)));
                    }
                }
            },
            _ => {}
        }
    });
}
