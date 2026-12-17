use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use tracing::{info, warn};

const FIGMA_ICON_SVG: &str = include_str!("../../../assets/figma-icon.svg");

/// Auto-registers a `.desktop` entry, icon, and `figma://` URI handler on Linux.
pub fn ensure_desktop_integration() {
    let Some(data_dir) = dirs::data_local_dir() else {
        return;
    };
    let Ok(exe_path) = std::env::current_exe() else {
        return;
    };

    let icon_dir = data_dir.join("icons/hicolor/scalable/apps");
    let icon_path = icon_dir.join("figma-finnos.svg");
    if fs::create_dir_all(&icon_dir).is_ok() {
        let _ = fs::write(&icon_path, FIGMA_ICON_SVG);
    }

    let apps_dir = data_dir.join("applications");
    let desktop_path = apps_dir.join("figma-finnos.desktop");
    if fs::create_dir_all(&apps_dir).is_ok() {
        let desktop_content = format!(
            "[Desktop Entry]\n\
             Name=Figma (FinnOS)\n\
             Comment=Fast native Rust Figma Desktop client for Linux\n\
             Exec=\"{}\" %U\n\
             Icon=figma-finnos\n\
             Terminal=false\n\
             Type=Application\n\
             Categories=Graphics;2DGraphics;VectorGraphics;Development;\n\
             MimeType=x-scheme-handler/figma;\n\
             StartupWMClass=figma-finnos\n",
            exe_path.display()
        );
        if let Err(err) = fs::write(&desktop_path, desktop_content) {
            warn!("Failed to write desktop file {}: {}", desktop_path.display(), err);
            return;
        }
        info!("Desktop entry updated at {}", desktop_path.display());

        let _ = Command::new("xdg-mime")
            .args(["default", "figma-finnos.desktop", "x-scheme-handler/figma"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();

        let _ = Command::new("update-desktop-database")
            .arg(&apps_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// Opens a URL in the user's default system browser via `xdg-open`.
pub fn open_in_default_browser(url: &str) {
    info!("Opening in default browser: {}", url);
    if let Err(err) = Command::new("xdg-open")
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        warn!("Failed to launch default browser via xdg-open: {}", err);
    }
}

/// Returns true if the URL is a Figma desktop OAuth redeem callback.
pub fn is_auth_redeem_url(url: &str) -> bool {
    url.contains("/app_auth/redeem") || url.contains("app_auth/redeem")
}

/// Converts a `figma://...` deep link into a `https://www.figma.com/...` URL.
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

pub fn ipc_socket_path() -> PathBuf {
    if let Some(runtime_dir) = dirs::runtime_dir() {
        runtime_dir.join("figma-finnos.sock")
    } else {
        PathBuf::from(format!(
            "/tmp/figma-finnos-{}.sock",
            std::env::var("USER").unwrap_or_else(|_| "user".into())
        ))
    }
}
