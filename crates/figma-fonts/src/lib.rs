pub mod parser;
pub mod scanner;
pub mod server;

use parser::{parse_font_file, AgentFontFace, FontFace};
use scanner::{find_font_files, stat_mtimes, ScanOptions};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Serialize)]
pub struct FontFilesPayload {
    #[serde(rename = "fontFiles")]
    pub font_files: HashMap<String, Vec<AgentFontFace>>,
    pub modified_at: Option<u64>,
    pub modified_fonts: Option<serde_json::Value>,
    pub package: &'static str,
    pub version: u32,
}

#[derive(Default)]
struct CacheState {
    fonts: HashMap<PathBuf, Vec<FontFace>>,
    mtimes: HashMap<PathBuf, u64>,
    last_scan_ms: u64,
}

#[derive(Clone)]
pub struct FontIndex {
    options: ScanOptions,
    state: Arc<RwLock<CacheState>>,
}

impl FontIndex {
    pub fn new(options: ScanOptions) -> Self {
        Self {
            options,
            state: Arc::new(RwLock::new(CacheState::default())),
        }
    }

    pub fn system_default() -> Self {
        Self::new(ScanOptions::system_default())
    }

    /// Incremental scan: only parses new or modified font files, using parallel worker threads.
    pub fn refresh(&self) {
        let paths = find_font_files(&self.options);
        let mtimes = stat_mtimes(&paths);

        let to_parse: Vec<PathBuf> = {
            let guard = self.state.read().unwrap();
            mtimes
                .iter()
                .filter_map(|(p, &mtime)| {
                    let needs_parse = match guard.mtimes.get(p) {
                        None => true,
                        Some(&prev) => mtime > prev,
                    };
                    if needs_parse {
                        Some(p.clone())
                    } else {
                        None
                    }
                })
                .collect()
        };

        let parsed_new = parse_files_parallel(&to_parse);

        let mut guard = self.state.write().unwrap();
        let mut next_fonts = HashMap::with_capacity(mtimes.len());
        for p in mtimes.keys() {
            if let Some(faces) = parsed_new.get(p) {
                next_fonts.insert(p.clone(), faces.clone());
            } else if let Some(existing) = guard.fonts.get(p) {
                next_fonts.insert(p.clone(), existing.clone());
            }
        }
        guard.fonts = next_fonts;
        guard.mtimes = mtimes;
        guard.last_scan_ms = now_ms();
    }

    pub fn get_fonts_map(&self) -> HashMap<String, Vec<FontFace>> {
        self.refresh();
        let guard = self.state.read().unwrap();
        guard
            .fonts
            .iter()
            .filter(|(_, faces)| !faces.is_empty())
            .map(|(p, faces)| (p.to_string_lossy().into_owned(), faces.clone()))
            .collect()
    }

    /// Returns the desktop font map with `user_installed: true` and `modified_at`.
    /// Uses the warmed cache if non-empty; otherwise refreshes first.
    pub fn get_desktop_fonts_map(&self) -> HashMap<String, Vec<AgentFontFace>> {
        let needs_init = self.state.read().unwrap().fonts.is_empty();
        if needs_init {
            self.refresh();
        }
        let guard = self.state.read().unwrap();
        let mut out = HashMap::with_capacity(guard.fonts.len());
        for (p, faces) in &guard.fonts {
            if faces.is_empty() {
                continue;
            }
            let modified_at = guard.mtimes.get(p).copied().unwrap_or(0) / 1000;
            let items: Vec<AgentFontFace> = faces
                .iter()
                .map(|f| AgentFontFace {
                    face: f.clone(),
                    modified_at,
                    user_installed: true,
                })
                .collect();
            out.insert(p.to_string_lossy().into_owned(), items);
        }
        out
    }

    pub fn get_font_files_payload(&self) -> FontFilesPayload {
        self.refresh();
        let guard = self.state.read().unwrap();
        let mut font_files = HashMap::with_capacity(guard.fonts.len());
        for (p, faces) in &guard.fonts {
            if faces.is_empty() {
                continue;
            }
            let modified_at = guard.mtimes.get(p).copied().unwrap_or(0) / 1000;
            let items: Vec<AgentFontFace> = faces
                .iter()
                .map(|f| AgentFontFace {
                    face: f.clone(),
                    modified_at,
                    user_installed: true,
                })
                .collect();
            font_files.insert(p.to_string_lossy().into_owned(), items);
        }
        FontFilesPayload {
            font_files,
            modified_at: None,
            modified_fonts: None,
            package: "figma-agent-linux",
            version: 1,
        }
    }

    pub fn has_known_font_file(&self, path: &Path) -> bool {
        let guard = self.state.read().unwrap();
        guard
            .fonts
            .get(path)
            .map(|faces| !faces.is_empty())
            .unwrap_or(false)
    }

    pub fn font_count(&self) -> usize {
        let guard = self.state.read().unwrap();
        guard.fonts.values().filter(|v| !v.is_empty()).count()
    }
}

fn parse_files_parallel(paths: &[PathBuf]) -> HashMap<PathBuf, Vec<FontFace>> {
    if paths.is_empty() {
        return HashMap::new();
    }
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .min(8)
        .min(paths.len());

    if threads <= 1 || paths.len() < 16 {
        return paths
            .iter()
            .map(|p| (p.clone(), parse_font_file(p)))
            .collect();
    }

    let chunk_size = paths.len().div_ceil(threads);
    let mut results = HashMap::with_capacity(paths.len());

    std::thread::scope(|s| {
        let mut handles = Vec::with_capacity(threads);
        for chunk in paths.chunks(chunk_size) {
            handles.push(s.spawn(move || {
                chunk
                    .iter()
                    .map(|p| (p.clone(), parse_font_file(p)))
                    .collect::<Vec<_>>()
            }));
        }
        for h in handles {
            if let Ok(chunk_res) = h.join() {
                for (p, faces) in chunk_res {
                    results.insert(p, faces);
                }
            }
        }
    });

    results
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::build_router;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};

    async fn oneshot(app: axum::Router, req: Request<Body>) -> axum::response::Response {
        use std::task::Poll;
        use tower_service::Service;
        let mut svc = app.into_service::<Body>();
        std::future::poll_fn(|cx| match svc.poll_ready(cx) {
            Poll::Ready(Ok(())) => Poll::Ready(()),
            Poll::Ready(Err(e)) => match e {},
            Poll::Pending => Poll::Pending,
        })
        .await;
        svc.call(req).await.unwrap()
    }

    #[test]
    fn scans_system_fonts_fast() {
        let index = FontIndex::system_default();
        let payload = index.get_font_files_payload();
        assert_eq!(payload.package, "figma-agent-linux");
        assert_eq!(payload.version, 1);
        assert!(
            !payload.font_files.is_empty(),
            "expected at least one local font on system"
        );
    }

    #[tokio::test]
    async fn font_http_endpoints_and_path_guard() {
        let index = FontIndex::system_default();
        index.refresh();
        let app = build_router(index);

        let resp = oneshot(
            app.clone(),
            Request::builder()
                .uri("/figma/version")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            resp.headers()
                .get("access-control-allow-private-network")
                .unwrap(),
            "true"
        );

        // Security check: arbitrary host files must never be served
        let resp = oneshot(
            app,
            Request::builder()
                .uri("/figma/font-file?file=/etc/passwd")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    }
}
