//! Temporary open-for-edit session manager with zero-idle-I/O Win32 `DirChangeWatcher`
//! monitoring and automatic stale-session cleanup.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, UNIX_EPOCH};

use shell_archive::Codepage;
use shell_archive::codecs::read_entry_bytes;
use shell_win32::DirChangeWatcher;

use crate::ui::TempEditBannerState;

const MAX_TEMP_EDIT_BYTES: usize = 256 * 1024 * 1024;
const INITIAL_WRITE_GRACE_MS: u64 = 600;
const WATCH_DEBOUNCE_MS: u64 = 350;
const WATCH_POLL_INTERVAL_MS: u64 = 150;

static NEXT_SESSION_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempFileWatchGuard {
    stop: Arc<AtomicBool>,
    signal: Arc<(Mutex<bool>, Condvar)>,
    worker: Option<JoinHandle<()>>,
}

impl TempFileWatchGuard {
    fn start(
        session_dir: PathBuf,
        temp_file: PathBuf,
        banner_template: TempEditBannerState,
        on_modified: Arc<dyn Fn(TempEditBannerState) + Send + Sync>,
    ) -> Option<Self> {
        let mut watcher = DirChangeWatcher::new(&session_dir)?;
        let stop = Arc::new(AtomicBool::new(false));
        let signal = Arc::new((Mutex::new(false), Condvar::new()));
        let stop_bg = Arc::clone(&stop);
        let signal_bg = Arc::clone(&signal);
        let worker = std::thread::Builder::new()
            .name("nanoarchive-temp-edit-watch".into())
            .spawn(move || {
                let started_at = Instant::now();
                let mut last_identity = read_archive_identity(&temp_file).ok();
                let mut last_fired: Option<Instant> = None;
                let (lock, cv) = &*signal_bg;

                while !stop_bg.load(Ordering::Acquire) {
                    let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
                    if *guard {
                        break;
                    }
                    let _ = cv.wait_timeout(guard, Duration::from_millis(WATCH_POLL_INTERVAL_MS));
                    if stop_bg.load(Ordering::Acquire) {
                        break;
                    }
                    if !watcher.take_changed() {
                        continue;
                    }
                    if started_at.elapsed() < Duration::from_millis(INITIAL_WRITE_GRACE_MS) {
                        last_identity = read_archive_identity(&temp_file).ok();
                        continue;
                    }
                    let current = read_archive_identity(&temp_file).ok();
                    if current.is_none() || current == last_identity {
                        continue;
                    }
                    last_identity = current;
                    if last_fired
                        .is_some_and(|t| t.elapsed() < Duration::from_millis(WATCH_DEBOUNCE_MS))
                    {
                        continue;
                    }
                    last_fired = Some(Instant::now());
                    on_modified(banner_template.clone());
                }
            })
            .ok()?;

        Some(Self {
            stop,
            signal,
            worker: Some(worker),
        })
    }
}

impl Drop for TempFileWatchGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let (lock, cv) = &*self.signal;
        if let Ok(mut stopped) = lock.lock() {
            *stopped = true;
        }
        cv.notify_all();
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

struct ActiveEditSession {
    archive_path: PathBuf,
    entry_path: String,
    archive_len: u64,
    archive_modified_nanos: Option<u128>,
    session_dir: PathBuf,
    _watcher: Option<TempFileWatchGuard>,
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
        let (archive_len, archive_modified_nanos) =
            read_archive_identity(archive_path).map_err(|e| format!("stat archive: {e}"))?;
        let bytes =
            read_entry_bytes(archive_path, entry_path, codepage, password, MAX_TEMP_EDIT_BYTES)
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

        let archive_path_owned = archive_path.to_path_buf();
        let archive_path_str = archive_path.to_string_lossy().into_owned();
        let archive_name = archive_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| archive_path_str.clone());

        let watcher = if headless {
            None
        } else {
            let banner_template = TempEditBannerState {
                archive_path: archive_path_str,
                archive_name,
                file_name: sanitized_name,
                entry_path: entry_path.to_owned(),
                temp_path: temp_file.to_string_lossy().into_owned(),
            };
            let guard = TempFileWatchGuard::start(
                session_dir.clone(),
                temp_file.clone(),
                banner_template,
                on_modified,
            );
            let _ = shell_win32::open_path_safely(&temp_file);
            guard
        };

        self.sessions.insert(
            temp_file.clone(),
            ActiveEditSession {
                archive_path: archive_path_owned,
                entry_path: entry_path.to_owned(),
                archive_len,
                archive_modified_nanos,
                session_dir,
                _watcher: watcher,
            },
        );
        Ok(temp_file)
    }

    /// Validates that `temp_path` belongs to an active edit session bound to `expected_archive`
    /// and `expected_entry`, and verifies that the original archive file has not been deleted or
    /// replaced on disk since the edit session started.
    pub fn validate_session_for_writeback(
        &self,
        expected_archive: &Path,
        expected_entry: &str,
        temp_path: &Path,
    ) -> Result<PathBuf, String> {
        let session = self
            .sessions
            .get(temp_path)
            .ok_or_else(|| "temporary edit session is no longer active".to_owned())?;
        if !paths_equal_ci(&session.archive_path, expected_archive) {
            return Err("write-back target archive does not match original edit session".to_owned());
        }
        if session.entry_path != expected_entry {
            return Err("write-back entry path does not match original edit session".to_owned());
        }
        if !temp_path.is_file() {
            return Err("temporary edited file no longer exists".to_owned());
        }
        let (cur_len, cur_mod) = read_archive_identity(&session.archive_path)
            .map_err(|e| format!("original archive is unavailable: {e}"))?;
        if cur_len != session.archive_len || cur_mod != session.archive_modified_nanos {
            return Err("original archive was modified or replaced on disk".to_owned());
        }
        Ok(session.archive_path.clone())
    }

    /// Cleans up all temporary edit sessions bound to `archive_path` (e.g., when closing its tab).
    pub fn cleanup_sessions_for_archive(&mut self, archive_path: &Path) {
        let keys: Vec<PathBuf> = self
            .sessions
            .iter()
            .filter(|(_, s)| paths_equal_ci(&s.archive_path, archive_path))
            .map(|(k, _)| k.clone())
            .collect();
        for key in keys {
            self.cleanup_session(&key);
        }
    }

    /// Returns `true` when `temp_path` is currently tracked as an active edit session.
    #[cfg(test)]
    pub fn has_session(&self, temp_path: &Path) -> bool {
        self.sessions.contains_key(temp_path)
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

fn read_archive_identity(path: &Path) -> std::io::Result<(u64, Option<u128>)> {
    let meta = fs::metadata(path)?;
    let modified_nanos = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos());
    Ok((meta.len(), modified_nanos))
}

fn paths_equal_ci(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
}

fn sanitize_temp_leaf(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || (c as u32) < 32
            {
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
