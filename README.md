<h1 align="center">
  <img src="assets/figma-icon.svg" alt="Figma" width="38" valign="middle" />
  Figma
</h1>

<p align="center">
  Fast, lightweight, native <b>Rust</b> Figma Desktop client for Linux (<code>aarch64</code> &amp; <code>x86_64</code>, Wayland &amp; X11) and OpenHarmony 6.1+<br/>
  with an integrated official-style tab bar, default-browser OAuth login, built-in <b>Local Font Server</b>, and <b>MCP Server</b>.
</p>

## Highlights

- **Official-Style Borderless UI** — Integrated `38px` `#1e1e1e` top bar with pinned Home (`⌂`) tab, hairline-separated file tabs (`#2c2c2c` active state), `+` new tab button, draggable window area (double-click to maximize), native GTK3 `⋯` overflow menu, and integrated Minimize / Maximize / Close controls—no separate OS titlebar.
- **Native Tabbed Workflow** — Clicking any Design, FigJam, Slides, or Prototype file from the Home / File Browser tab opens it automatically in a dedicated new tab while keeping Home pinned.
- **Default-Browser Login (`figma://` OAuth)** — Exposes `window.__figmaDesktop` so Figma's native **"Log in with browser"** flow opens your default system browser (`xdg-open`) for Google/SSO/Passkey login and completes via `figma://app_auth/redeem` straight back into the running app.
- **Ultra-Light & Fast** — ~5 MB stripped Rust binary (`tao` + `wry` + GTK3 / WebKitGTK), 2-thread background Tokio runtime, zero idle JS polling (event-driven `MutationObserver`), hardware-accelerated WebGL & smooth scrolling, and immediate resource cleanup on tab close.
- **Built-in Rust Local Font Agent (`127.0.0.1:44950`)** — Parallel, zero-full-read SFNT/TTF/OTF/TTC/OTC parser (`crates/figma-fonts`) using `fc-list` with recursive directory-walk fallback. Exposes `/figma/version`, `/figma/font-files`, and `/figma/font-file` (strictly restricted to scanned font paths) with Figma CORS + Private Network headers.
- **Built-in Rust MCP Server (`127.0.0.1:3845/mcp`)** — Modeled on [arximus88/figma-linux-next](https://github.com/arximus88/figma-linux-next) (`crates/figma-mcp`). Supports Streamable HTTP (`POST /mcp`, MCP `2025-03-26`), legacy SSE (`GET /sse` + `POST /messages`), `/assets/{id}`, and `/health`.
  - **12 Tools**: `get_design_context`, `get_metadata`, `get_file_info`, `get_selection`, `get_screenshot`, `get_variable_defs`, `get_styles`, `download_assets`, `whoami`, `get_code_connect_map`, `add_code_connect_map`, and `use_figma` (atomic `commitUndo`/`triggerUndo` rollback on error).
- **Native Linux System Tray & Single-Instance** — Pure-Rust StatusNotifierItem (`ksni`) for KDE Plasma, GNOME, Waybar, etc., plus automatic `figma.desktop` + `x-scheme-handler/figma` registration and Unix-socket single-instance forwarding.

## Install

Download the latest release from [GitHub Releases](https://github.com/Finn-Technologies/Figma-Rust/releases):

- **Fedora / DNF (`aarch64` & `x86_64`)**:
  ```bash
  sudo dnf install ./figma-1.0.0-1.*.rpm
  ```
- **OpenHarmony 6.1+ (`arm64`)**:
  ```bash
  hdc install figma-1.0.0-arm64.hap
  ```

## Prerequisites

### Fedora / Gravity Linux
```bash
sudo dnf install -y gtk3-devel webkit2gtk4.1-devel libsoup3-devel pkgconf-pkg-config
```

### Debian / Ubuntu
```bash
sudo apt install -y libgtk-3-dev libwebkit2gtk-4.1-dev libsoup-3.0-dev pkg-config
```

### Arch Linux
```bash
sudo pacman -S gtk3 webkit2gtk-4.1 libsoup3 pkgconf
```

You also need a Rust toolchain (`rustup` / `cargo`).

## Build & Run

```bash
# Build optimized release binary
make build

# Run it
make run

# Run tests (figma-fonts + figma-mcp)
make test
```

Or directly:
```bash
cargo build --release -p figma
./target/release/figma
```

## Keyboard Shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl+T` | Open a new tab |
| `Ctrl+W` | Close active file tab |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Next / previous tab |
| `Ctrl+1` … `Ctrl+9` | Switch to tab N (`Ctrl+1` = Home) |
| Middle-click on tab | Close file tab |
| `Ctrl+R` | Reload active tab |
| `F12` or `Ctrl+Alt+I` | Open WebKit DevTools for active tab |

## Connecting an MCP Client

Point Claude Code, Cursor, Antigravity, or any MCP-compatible assistant at `http://127.0.0.1:3845/mcp` (or `http://127.0.0.1:3845/sse` for legacy SSE clients):

```json
{
  "mcpServers": {
    "figma": {
      "url": "http://127.0.0.1:3845/mcp"
    }
  }
}
```

You can copy the endpoint URL or toggle `use_figma` write tools (`RW`/`RO`) anytime from the `⋯` menu or the system tray.

## Configuration & Environment Variables

Settings persist automatically in `~/.config/figma/config.json`, and WebView login/cache persists in `~/.local/share/figma/webview`.

| Variable | Description |
| --- | --- |
| `FIGMA_MCP_PORT` | Override MCP server port (default `3845`) |
| `FIGMA_MCP_WRITE_TOOLS` | `1`/`0` to enable/disable `use_figma` |
| `FIGMA_MCP_TOKEN` | Optional Bearer token for MCP authentication |
| `FIGMA_MCP_DISABLED=1` | Disable built-in MCP server |
| `FIGMA_BUILTIN_FONT_AGENT_DISABLED=1` | Disable built-in font server on `:44950` |
| `RUST_LOG` | Logging filter (e.g. `debug`, `info`) |

## OpenHarmony 6.1+ (Stage-Model HAP)

The same Rust `figma-fonts` and `figma-mcp` engines power the **OpenHarmony 6.1+** port:

- **Rust N-API module** (`crates/figma-ohos`): Compiles to `libfigma_ohos.so` (`aarch64-unknown-linux-ohos` / `x86_64-unknown-linux-ohos`), scanning OpenHarmony system & user fonts (`/system/fonts`, `/system/etc/fonts`, `/data/service/el1/public/themes/fonts`) and running the built-in MCP server (`127.0.0.1:3845/mcp`) and local font server (`127.0.0.1:44950`).
- **ArkTS + ArkWeb Stage-Model HAP** (`ohos/`): Official-style `38vp` integrated top bar with pinned Home tab, multi-tab `ArkWeb` stack, `figma://` URI scheme handler (`module.json5`), default-browser OAuth (`context.openLink`), native local fonts via `registerJavaScriptProxy`, and live MCP `runJavaScript` bridge.

```bash
# Install the OpenHarmony Rust target
rustup target add aarch64-unknown-linux-ohos

# Cross-compile libfigma_ohos.so and assemble the HAP (requires OHOS_NDK_HOME or ohrs + hvigorw)
OHOS_NDK_HOME=/path/to/openharmony-6.1/native make build-ohos
```

## Workspace Structure

```text
Cargo.toml
Makefile
crates/
  figma-fonts/   # Parallel local font scanner (Linux + OpenHarmony), SFNT/TTC parser, HTTP agent (:44950)
  figma-mcp/     # Streamable HTTP & SSE MCP server (:3845) + Figma Plugin API bridge
  figma-app/     # Linux native GTK3/WebKitGTK desktop shell, CSD shadow, integrated tab bar, ksni tray
  figma-ohos/    # OpenHarmony 6.1+ Rust N-API native backend (libfigma_ohos.so)
ohos/            # OpenHarmony 6.1+ Stage-Model ArkTS + ArkWeb HAP project
scripts/
  build-ohos.sh  # OpenHarmony cross-compilation and HAP assembly script
```

## License

MIT. Figma is a trademark of Figma, Inc.; this project is an unofficial native Linux client.
