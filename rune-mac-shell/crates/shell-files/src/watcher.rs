//! Debounced directory watcher backed by `notify = "8"`.
//!
//! Coalesces bursts of filesystem events (~80 ms with a bounded max-wait cap so continuous
//! writes never starve refresh), reuses a single `RecommendedWatcher` and single resident
//! debounce thread across directory switches (including expanded outline subdirectories), and
//! immediately unregisters OS directory handles on `stop()`.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use notify::{Config, Event, RecommendedWatcher, RecursiveMode, Watcher};

/// Default debounce window for coalescing filesystem notifications.
pub const DEFAULT_DEBOUNCE_MS: u64 = 80;
/// Upper bound on coalescing delay under continuous writes so the UI never starves.
const MAX_DEBOUNCE_FACTOR: u32 = 3;
const MIN_MAX_WAIT_MS: u64 = 200;

/// Callback invoked whenever a watched directory experiences a coalesced change.
pub type WatchCallback = Box<dyn Fn(PathBuf) + Send + 'static>;

enum DebounceMsg {
    Event(PathBuf),
    Clear(PathBuf),
    ClearAll,
    Shutdown,
}

#[derive(Default)]
struct ActiveWatches {
    primary: Option<PathBuf>,
    extras: Vec<PathBuf>,
}

impl ActiveWatches {
    fn all_dirs(&self) -> Vec<PathBuf> {
        let mut out = Vec::with_capacity(usize::from(self.primary.is_some()) + self.extras.len());
        if let Some(p) = &self.primary {
            out.push(p.clone());
        }
        out.extend(self.extras.iter().cloned());
        out
    }

    fn contains(&self, dir: &Path) -> bool {
        let key = normalize_watch_key(dir);
        self.primary
            .as_ref()
            .is_some_and(|p| normalize_watch_key(p) == key)
            || self
                .extras
                .iter()
                .any(|p| normalize_watch_key(p) == key)
    }

    fn resolve_event_dirs(&self, event: &Event) -> Vec<PathBuf> {
        if self.extras.is_empty() {
            return self.primary.iter().cloned().collect();
        }
        let mut matched = Vec::new();
        let mut seen = HashSet::new();
        let all = self.all_dirs();
        for ev_path in &event.paths {
            let ev_key = normalize_watch_key(ev_path);
            let parent_key = ev_path.parent().map(normalize_watch_key);
            for watched in &all {
                let w_key = normalize_watch_key(watched);
                let hit = ev_key == w_key || parent_key.as_deref() == Some(w_key.as_str());
                if hit && seen.insert(w_key) {
                    matched.push(watched.clone());
                }
            }
        }
        if matched.is_empty()
            && let Some(primary) = &self.primary
        {
            matched.push(primary.clone());
        }
        matched
    }
}

fn normalize_watch_key(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('/', "\\");
    let stripped = raw
        .strip_prefix(r"\\?\UNC\")
        .or_else(|| raw.strip_prefix(r"\\?\unc\"))
        .map(|rest| format!(r"\\{rest}"))
        .or_else(|| raw.strip_prefix(r"\\?\").map(str::to_owned))
        .unwrap_or(raw);
    let trimmed = stripped.trim_end_matches('\\');
    if trimmed.len() == 2 && trimmed.as_bytes()[1] == b':' {
        format!("{trimmed}\\").to_ascii_lowercase()
    } else if trimmed.is_empty() {
        stripped.to_ascii_lowercase()
    } else {
        trimmed.to_ascii_lowercase()
    }
}

fn normalize_watch_target(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    let trimmed = raw.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return PathBuf::from(format!("{trimmed}\\"));
    }
    path.to_path_buf()
}

fn watch_path_with_fallback(watcher: &mut RecommendedWatcher, dir: &Path) -> io::Result<PathBuf> {
    match watcher.watch(dir, RecursiveMode::NonRecursive) {
        Ok(()) => Ok(dir.to_path_buf()),
        Err(first_err) => {
            if let Ok(canon) = std::fs::canonicalize(dir)
                && canon != dir
                && watcher.watch(&canon, RecursiveMode::NonRecursive).is_ok()
            {
                return Ok(canon);
            }
            Err(io::Error::other(first_err.to_string()))
        }
    }
}

/// Dynamic debounced filesystem watcher reusing one OS watcher and one resident debounce thread
/// across directory switches and optional expanded subdirectories.
pub struct DebouncedDirWatcher {
    debounce: Duration,
    callback: Option<WatchCallback>,
    watched_dir: Option<PathBuf>,
    watched_os_path: Option<PathBuf>,
    extra_dirs: Vec<PathBuf>,
    extra_os_paths: HashMap<String, PathBuf>,
    active_watches: Arc<Mutex<ActiveWatches>>,
    watcher: Option<RecommendedWatcher>,
    tx: Option<mpsc::Sender<DebounceMsg>>,
    handle: Option<JoinHandle<()>>,
}

impl DebouncedDirWatcher {
    /// Creates a new inactive watcher with the default ~80 ms debounce window.
    #[must_use]
    pub fn new(callback: WatchCallback) -> Self {
        Self::with_debounce(Duration::from_millis(DEFAULT_DEBOUNCE_MS), callback)
    }

    /// Creates a new inactive watcher with a custom debounce duration.
    #[must_use]
    pub fn with_debounce(debounce: Duration, callback: WatchCallback) -> Self {
        Self {
            debounce,
            callback: Some(callback),
            watched_dir: None,
            watched_os_path: None,
            extra_dirs: Vec::new(),
            extra_os_paths: HashMap::new(),
            active_watches: Arc::new(Mutex::new(ActiveWatches::default())),
            watcher: None,
            tx: None,
            handle: None,
        }
    }

    /// Returns the currently watched primary directory, if active.
    #[must_use]
    pub fn watched_dir(&self) -> Option<&Path> {
        self.watched_dir.as_deref()
    }

    /// Returns `true` when an OS directory watch handle is currently active.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.watched_dir.is_some() || !self.extra_dirs.is_empty()
    }

    /// Dynamically switches the primary watched directory by unwatching the previous path and
    /// watching `dir` on the existing `RecommendedWatcher` without stopping the debounce thread.
    pub fn watch(&mut self, dir: PathBuf) -> io::Result<()> {
        let dir = normalize_watch_target(&dir);
        if self.watcher.is_some()
            && self
                .watched_dir
                .as_ref()
                .is_some_and(|prev| normalize_watch_key(prev) == normalize_watch_key(&dir))
        {
            return Ok(());
        }
        self.watch_inner(dir)
    }

    /// Forces the OS directory watch handle for `dir` to be re-registered (used by explicit
    /// F5 / Refresh so any invalidated or missed directory handle is immediately recovered).
    pub fn rewatch(&mut self, dir: PathBuf) -> io::Result<()> {
        let dir = normalize_watch_target(&dir);
        let prev_os = self.watched_os_path.take();
        if let Some(prev) = self.watched_dir.take()
            && let Some(w) = self.watcher.as_mut()
        {
            let target = prev_os.as_deref().unwrap_or(prev.as_path());
            let _ = w.unwatch(target);
        }
        if let Ok(mut guard) = self.active_watches.lock() {
            guard.primary = None;
        }
        self.watch_inner(dir)
    }

    fn watch_inner(&mut self, dir: PathBuf) -> io::Result<()> {
        self.ensure_initialized()?;

        let prev_os = self.watched_os_path.take();
        if let Some(prev) = self.watched_dir.take() {
            let still_in_extras = self
                .extra_dirs
                .iter()
                .any(|p| normalize_watch_key(p) == normalize_watch_key(&prev));
            if !still_in_extras
                && let Some(w) = self.watcher.as_mut()
            {
                let target = prev_os.as_deref().unwrap_or(prev.as_path());
                let _ = w.unwatch(target);
            }
            if let Some(tx) = &self.tx {
                let _ = tx.send(DebounceMsg::Clear(prev));
            }
        }
        if let Ok(mut guard) = self.active_watches.lock() {
            guard.primary = Some(dir.clone());
        }

        let dir_key = normalize_watch_key(&dir);
        let already_in_extras = self
            .extra_dirs
            .iter()
            .any(|p| normalize_watch_key(p) == dir_key);
        if already_in_extras {
            self.watched_os_path = self.extra_os_paths.get(&dir_key).cloned();
        } else {
            let Some(w) = self.watcher.as_mut() else {
                return Err(io::Error::other("watcher not initialized"));
            };
            match watch_path_with_fallback(w, &dir) {
                Ok(os_path) => self.watched_os_path = Some(os_path),
                Err(err) => {
                    if let Ok(mut guard) = self.active_watches.lock() {
                        guard.primary = None;
                    }
                    return Err(err);
                }
            }
        }
        self.watched_dir = Some(dir);
        Ok(())
    }

    /// Synchronizes additional non-recursive directories to watch alongside the primary directory
    /// (for example, expanded outline folders in List view).
    pub fn set_extra_dirs(&mut self, dirs: Vec<PathBuf>) {
        let primary_key = self.watched_dir.as_deref().map(normalize_watch_key);
        let mut desired = Vec::new();
        let mut desired_keys = HashSet::new();
        for dir in dirs {
            let dir = normalize_watch_target(&dir);
            let key = normalize_watch_key(&dir);
            if key.is_empty() || primary_key.as_deref() == Some(key.as_str()) {
                continue;
            }
            if desired_keys.insert(key) {
                desired.push(dir);
            }
        }

        if desired.is_empty() && self.extra_dirs.is_empty() {
            return;
        }
        if !desired.is_empty() && self.ensure_initialized().is_err() {
            return;
        }

        let old_extras = std::mem::take(&mut self.extra_dirs);
        let mut old_keys = HashSet::new();
        for old in old_extras {
            let key = normalize_watch_key(&old);
            if desired_keys.contains(&key) {
                old_keys.insert(key);
                self.extra_dirs.push(old);
            } else {
                let os_path = self.extra_os_paths.remove(&key);
                if primary_key.as_deref() != Some(key.as_str())
                    && let Some(w) = self.watcher.as_mut()
                {
                    let target = os_path.as_deref().unwrap_or(old.as_path());
                    let _ = w.unwatch(target);
                }
                if let Some(tx) = &self.tx {
                    let _ = tx.send(DebounceMsg::Clear(old));
                }
            }
        }

        for dir in desired {
            let key = normalize_watch_key(&dir);
            if old_keys.contains(&key) {
                continue;
            }
            if let Some(w) = self.watcher.as_mut()
                && let Ok(os_path) = watch_path_with_fallback(w, &dir)
            {
                self.extra_os_paths.insert(key, os_path);
                self.extra_dirs.push(dir);
            }
        }

        if let Ok(mut guard) = self.active_watches.lock() {
            guard.extras = self.extra_dirs.clone();
        }
    }

    /// Immediately unregisters all watched OS directory handles without blocking on `join()`.
    pub fn stop(&mut self) {
        let prev_os = self.watched_os_path.take();
        if let Some(prev) = self.watched_dir.take()
            && let Some(w) = self.watcher.as_mut()
        {
            let target = prev_os.as_deref().unwrap_or(prev.as_path());
            let _ = w.unwatch(target);
        }
        for extra in self.extra_dirs.drain(..) {
            let key = normalize_watch_key(&extra);
            let os_path = self.extra_os_paths.remove(&key);
            if let Some(w) = self.watcher.as_mut() {
                let target = os_path.as_deref().unwrap_or(extra.as_path());
                let _ = w.unwatch(target);
            }
        }
        self.extra_os_paths.clear();
        if let Ok(mut guard) = self.active_watches.lock() {
            guard.primary = None;
            guard.extras.clear();
        }
        if let Some(tx) = &self.tx {
            let _ = tx.send(DebounceMsg::ClearAll);
        }
    }

    fn ensure_initialized(&mut self) -> io::Result<()> {
        if self.watcher.is_some() && self.tx.is_some() {
            return Ok(());
        }
        let Some(cb) = self.callback.take() else {
            return Err(io::Error::other("watcher callback unavailable"));
        };
        let (tx, rx) = mpsc::channel::<DebounceMsg>();
        let debounce = self.debounce;
        let max_wait = (debounce * MAX_DEBOUNCE_FACTOR).max(Duration::from_millis(MIN_MAX_WAIT_MS));
        let active_for_notify = Arc::clone(&self.active_watches);
        let tx_for_notify = tx.clone();

        let raw_watcher = match RecommendedWatcher::new(
            move |res: notify::Result<Event>| {
                let dirs = match res {
                    Ok(ev) => {
                        if matches!(ev.kind, notify::EventKind::Access(_)) {
                            return;
                        }
                        active_for_notify
                            .lock()
                            .ok()
                            .map(|g| g.resolve_event_dirs(&ev))
                            .unwrap_or_default()
                    }
                    // Queue overflow / rescan errors must still refresh every watched directory.
                    Err(_) => active_for_notify
                        .lock()
                        .ok()
                        .map(|g| g.all_dirs())
                        .unwrap_or_default(),
                };
                for dir in dirs {
                    let _ = tx_for_notify.send(DebounceMsg::Event(dir));
                }
            },
            Config::default(),
        ) {
            Ok(w) => w,
            Err(err) => {
                self.callback = Some(cb);
                return Err(io::Error::other(err.to_string()));
            }
        };

        let active_for_loop = Arc::clone(&self.active_watches);
        let thread_handle = match thread::Builder::new()
            .name("nanofiles-watcher-debounce".into())
            .spawn(move || {
                debounce_loop(rx, debounce, max_wait, &active_for_loop, &*cb);
            }) {
            Ok(h) => h,
            Err(err) => {
                return Err(io::Error::other(err.to_string()));
            }
        };

        self.tx = Some(tx);
        self.watcher = Some(raw_watcher);
        self.handle = Some(thread_handle);
        Ok(())
    }
}

impl Drop for DebouncedDirWatcher {
    fn drop(&mut self) {
        self.stop();
        self.watcher = None;
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(DebounceMsg::Shutdown);
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn debounce_loop(
    rx: mpsc::Receiver<DebounceMsg>,
    debounce: Duration,
    max_wait: Duration,
    active_watches: &Arc<Mutex<ActiveWatches>>,
    callback: &dyn Fn(PathBuf),
) {
    // key -> (canonical PathBuf to notify, first_seen, next_deadline)
    let mut pending: HashMap<String, (PathBuf, Instant, Instant)> = HashMap::new();

    loop {
        let next_deadline = pending.values().map(|(_, _, dl)| *dl).min();
        let msg = match next_deadline {
            None => match rx.recv() {
                Ok(m) => Some(m),
                Err(_) => break,
            },
            Some(deadline) => {
                let wait = deadline.saturating_duration_since(Instant::now());
                match rx.recv_timeout(wait) {
                    Ok(m) => Some(m),
                    Err(mpsc::RecvTimeoutError::Timeout) => None,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        };

        match msg {
            Some(DebounceMsg::Event(dir)) => {
                let now = Instant::now();
                let key = normalize_watch_key(&dir);
                pending
                    .entry(key)
                    .and_modify(|(stored_dir, first_seen, deadline)| {
                        *stored_dir = dir.clone();
                        let cap = *first_seen + max_wait;
                        *deadline = (now + debounce).min(cap);
                    })
                    .or_insert_with(|| (dir, now, now + debounce));
            }
            Some(DebounceMsg::Clear(dir)) => {
                pending.remove(&normalize_watch_key(&dir));
            }
            Some(DebounceMsg::ClearAll) => {
                pending.clear();
            }
            Some(DebounceMsg::Shutdown) => break,
            None => {}
        }

        let now = Instant::now();
        let ready: Vec<(String, PathBuf)> = pending
            .iter()
            .filter(|(_, (_, _, deadline))| *deadline <= now)
            .map(|(k, (dir, _, _))| (k.clone(), dir.clone()))
            .collect();
        for (key, dir) in ready {
            pending.remove(&key);
            let still_active = active_watches
                .lock()
                .ok()
                .is_some_and(|g| g.contains(&dir));
            if still_active {
                callback(dir);
            }
        }
    }
}
