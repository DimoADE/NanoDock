//! Temporary open-for-edit session manager with `notify` filesystem watching and automatic cleanup.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use shell_archive::Codepage;
use shell_archive::codecs::read_entry_bytes;
use shell_ui::archive::TempEditBannerState;

const MAX_TEMP_EDIT_BYTES: usize = 256 * 1024 * 1024;
const INITIAL_WRITE_GRACE_MS: u64 = 600;

static NEXT_SESSION_SEQ: AtomicU64 = AtomicU64::new(1);

struct ActiveEditSession {
    session_dir: PathBuf,
    _watcher: Option<RecommendedWatcher>,
}

/// Manages temporary extraction sessions (`%TEMP%\NanoArchive\session-<pid>-<id>\`) when a user
/// double-clicks a file inside an archive, watching for saves so the UI can prompt atomic write-back.
#[derive(Default)]
pub struct TempEditManager {
    sessions: HashMap<PathBuf, ActiveEditSession>,
}

impl TempEditManager {
    pub fn new() -> Self {
        cleanup_stale_dead_pid_sessions();
        Self::default()
    }

    /// Extracts `entry_path` from `archive_path` into a process-scoped session dir, launches the
    /// OS default handler (when `!headless`), and watches the file for saves.
    pub fn open_entry_for_edit(
        &mut self,
        archive_path: &Path,
        entry_path: &str,
        codepage: Codepage,
        password: Option<&str>,
        headless: bool,
        on_modified: Arc<dyn Fn(TempEditBannerState) + Send + Sync>,
    ) -> Result<PathBuf, String> {
        let bytes = read_entry_bytes(archive_path, entry_path, codepage, password, MAX_TEMP_EDIT_BYTES)
            .map_err(|e| e.to_string())?;
        let seq = NEXT_SESSION_SEQ.fetch_add(1, Ordering::Relaxed);
        let session_dir = temp_root_dir().join(format!("session-{}-{seq}", std::process::id()));
        fs::create_dir_all(&session_dir).map_err(|e| format!("create temp session dir: {e}"))?;

        let file_name = entry_path
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or("entry.bin");
        let sanitized_name = sanitize_temp_leaf(file_name);
        let temp_file = session_dir.join(&sanitized_name);
        fs::write(&temp_file, &bytes).map_err(|e| format!("write temp edit file: {e}"))?;

        let watcher = if headless {
            None
        } else {
            let watched_path = temp_file.clone();
            let watched_name = sanitized_name.clone();
            let entry_owned = entry_path.to_owned();
            let started_at = Instant::now();
            let last_fired = Arc::new(Mutex::new(None::<Instant>));
            let mut w = notify::recommended_watcher(move |res: notify::Result<Event>| {
                let Ok(ev) = res else { return };
                if started_at.elapsed() < Duration::from_millis(INITIAL_WRITE_GRACE_MS) {
                    return;
                }
                let matches_file = ev.paths.iter().any(|p| {
                    p.file_name()
                        .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(&watched_name))
                });
                if !matches_file || !ev.kind.is_modify() && !ev.kind.is_create() {
                    return;
                }
                if let Ok(mut slot) = last_fired.lock() {
                    if slot.is_some_and(|t| t.elapsed() < Duration::from_millis(350)) {
                        return;
                    }
                    *slot = Some(Instant::now());
                }
                on_modified(TempEditBannerState {
                    file_name: watched_name.clone(),
                    entry_path: entry_owned.clone(),
                    temp_path: watched_path.to_string_lossy().into_owned(),
                });
            })
            .ok();
            if let Some(ref mut watcher_ref) = w {
                let _ = watcher_ref.watch(&session_dir, RecursiveMode::NonRecursive);
            }
            let _ = shell_win32::open_path_safely(&temp_file);
            w
        };

        self.sessions.insert(
            temp_file.clone(),
            ActiveEditSession {
                session_dir,
                _watcher: watcher,
            },
        );
        Ok(temp_file)
    }

    /// Cleans up a single temporary edit session directory and stops its watcher.
    pub fn cleanup_session(&mut self, temp_path: &Path) {
        if let Some(session) = self.sessions.remove(temp_path) {
            drop(session._watcher);
            let _ = fs::remove_dir_all(&session.session_dir);
        }
    }

    /// Cleans up all active temporary edit sessions immediately.
    pub fn cleanup_all(&mut self) {
        for (_, session) in self.sessions.drain() {
            drop(session._watcher);
            let _ = fs::remove_dir_all(&session.session_dir);
        }
    }
}

impl Drop for TempEditManager {
    fn drop(&mut self) {
        self.cleanup_all();
    }
}

fn temp_root_dir() -> PathBuf {
    std::env::temp_dir().join("NanoArchive")
}

fn sanitize_temp_leaf(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || (c as u32) < 32 {
                '_'
            } else {
                c
            }
        })
        .collect();
    if clean.is_empty() || clean == "." || clean == ".." {
        "entry.bin".to_owned()
    } else {
        clean
    }
}

fn cleanup_stale_dead_pid_sessions() {
    let root = temp_root_dir();
    let Ok(entries) = fs::read_dir(&root) else {
        return;
    };
    let my_pid = std::process::id();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(rest) = name.strip_prefix("session-") else {
            continue;
        };
        let Some((pid_str, _)) = rest.split_once('-') else {
            continue;
        };
        if let Ok(pid) = pid_str.parse::<u32>()
            && pid != my_pid
            && shell_win32::is_process_alive(pid) == Some(false)
        {
            let _ = fs::remove_dir_all(&path);
        }
    }
}
