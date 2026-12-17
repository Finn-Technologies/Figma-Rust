use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(not(target_env = "ohos"))]
use std::process::{Command, Stdio};
use std::time::UNIX_EPOCH;

pub fn is_font_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| matches!(ext.to_ascii_lowercase().as_str(), "ttf" | "otf" | "ttc" | "otc"))
        .unwrap_or(false)
}

pub fn default_directories() -> Vec<PathBuf> {
    let mut dirs_out = Vec::with_capacity(8);
    // OpenHarmony / HarmonyOS system & user font directories
    dirs_out.push(PathBuf::from("/system/fonts"));
    dirs_out.push(PathBuf::from("/system/etc/fonts"));
    dirs_out.push(PathBuf::from("/data/service/el1/public/themes/fonts"));
    dirs_out.push(PathBuf::from("/data/storage/el2/base/files/fonts"));
    // Standard Linux XDG & system font directories
    if let Some(data_dir) = dirs::data_local_dir() {
        dirs_out.push(data_dir.join("fonts"));
    }
    if let Some(home) = dirs::home_dir() {
        dirs_out.push(home.join(".fonts"));
    }
    dirs_out.push(PathBuf::from("/usr/local/share/fonts"));
    dirs_out.push(PathBuf::from("/usr/share/fonts"));
    dirs_out
}

#[cfg(not(target_env = "ohos"))]
fn try_fc_list() -> Option<Vec<PathBuf>> {
    let output = Command::new("fc-list")
        .args([":", "file"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut seen = HashSet::new();
    let mut paths = Vec::new();

    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let stripped = trimmed.strip_suffix(':').unwrap_or(trimmed);
        let p = PathBuf::from(stripped);
        if is_font_extension(&p) && seen.insert(p.clone()) {
            paths.push(p);
        }
    }

    if paths.is_empty() {
        None
    } else {
        Some(paths)
    }
}

fn walk_dir(dir: &Path, found: &mut Vec<PathBuf>, visited: &mut HashSet<PathBuf>, depth: usize) {
    if depth > 10 {
        return;
    }
    let Ok(real) = fs::canonicalize(dir) else {
        return;
    };
    if !visited.insert(real) {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };

    for entry in entries.flatten() {
        let full = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            walk_dir(&full, found, visited, depth + 1);
        } else if ft.is_file() {
            if is_font_extension(&full) {
                found.push(full);
            }
        } else if ft.is_symlink() {
            let Ok(meta) = fs::metadata(&full) else {
                continue;
            };
            if meta.is_dir() {
                walk_dir(&full, found, visited, depth + 1);
            } else if meta.is_file() && is_font_extension(&full) {
                found.push(full);
            }
        }
    }
}

pub fn manual_scan(directories: &[PathBuf]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut visited = HashSet::new();
    for dir in directories {
        if dir.is_dir() {
            walk_dir(dir, &mut found, &mut visited, 0);
        }
    }
    found
}

#[derive(Debug, Clone, Default)]
pub struct ScanOptions {
    pub directories: Option<Vec<PathBuf>>,
    pub use_fc_list: bool,
}

impl ScanOptions {
    pub fn system_default() -> Self {
        Self {
            directories: None,
            use_fc_list: true,
        }
    }
}

pub fn find_font_files(options: &ScanOptions) -> Vec<PathBuf> {
    if let Some(ref dirs) = options.directories {
        return manual_scan(dirs);
    }
    #[cfg(not(target_env = "ohos"))]
    if options.use_fc_list {
        if let Some(paths) = try_fc_list() {
            return paths;
        }
    }
    manual_scan(&default_directories())
}

pub fn stat_mtimes(paths: &[PathBuf]) -> HashMap<PathBuf, u64> {
    let mut result = HashMap::with_capacity(paths.len());
    for p in paths {
        if let Ok(meta) = fs::metadata(p) {
            if let Ok(modified) = meta.modified() {
                if let Ok(dur) = modified.duration_since(UNIX_EPOCH) {
                    result.insert(p.clone(), dur.as_millis() as u64);
                }
            }
        }
    }
    result
}
