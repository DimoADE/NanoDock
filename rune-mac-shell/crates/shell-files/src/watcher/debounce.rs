//! Debounced & coalesced directory watcher facade backed by dual-isolated Windows IOCP loops.
//!
//! Preserves 100% backward compatibility with the legacy `DebouncedDirWatcher` API while adding
//! [`DebouncedDirWatcher::with_delta_callback`] for incremental [`DirDeltaBatch`] patching.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::model::{DirDeltaBatch, DirDeltaOp};

use super::iocp::{IocpWatchEvent, IocpWatcherEngine};

/// Default debounce window for coalescing filesystem notifications.
pub const DEFAULT_DEBOUNCE_MS: u64 = 80;
/// Upper bound on coalescing delay under continuous writes so the UI never starves.
const MAX_DEBOUNCE_FACTOR: u32 = 3;
const MIN_MAX_WAIT_MS: u64 = 200;
/// Above this op count inside a single debounce window, collapse to a full rescan.
const MAX_COALESCED_OPS: usize = 512;

/// Callback invoked whenever a watched directory requires a full refresh (or legacy notification).
pub type WatchCallback = Box<dyn Fn(PathBuf) + Send + 'static>;
/// Callback invoked with coalesced incremental delta operations for a watched directory.
pub type DeltaCallback = Box<dyn Fn(DirDeltaBatch) + Send + 'static>;

enum DebounceMsg {
    Iocp(IocpWatchEvent),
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
}

struct PendingDirBatch {
    dir: PathBuf,
    first_seen: Instant,
    deadline: Instant,
    ops: Vec<DirDeltaOp>,
    requires_rescan: bool,
}

/// Dynamic debounced filesystem watcher reusing local/network isolated IOCP workers and one
/// resident debounce thread across directory switches and optional expanded subdirectories.
pub struct DebouncedDirWatcher {
    debounce: Duration,
    on_change: Option<WatchCallback>,
    on_delta: Option<DeltaCallback>,
    watched_dir: Option<PathBuf>,
    extra_dirs: Vec<PathBuf>,
    active_watches: Arc<Mutex<ActiveWatches>>,
    backend: Option<IocpWatcherEngine>,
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
            on_change: Some(callback),
            on_delta: None,
            watched_dir: None,
            extra_dirs: Vec::new(),
            active_watches: Arc::new(Mutex::new(ActiveWatches::default())),
            backend: None,
            tx: None,
            handle: None,
        }
    }

    /// Creates a new inactive watcher emitting coalesced incremental [`DirDeltaBatch`] updates
    /// via `on_delta`, while invoking `on_change` as a full-rescan fallback on buffer overflow.
    #[must_use]
    pub fn with_delta_callback(
        on_change: WatchCallback,
        on_delta: DeltaCallback,
        debounce: Duration,
    ) -> Self {
        Self {
            debounce,
            on_change: Some(on_change),
            on_delta: Some(on_delta),
            watched_dir: None,
            extra_dirs: Vec::new(),
            active_watches: Arc::new(Mutex::new(ActiveWatches::default())),
            backend: None,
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
    /// registering `dir` on the isolated IOCP backend without stopping the debounce thread.
    pub fn watch(&mut self, dir: PathBuf) -> io::Result<()> {
        let dir = normalize_watch_target(&dir);
        if self.backend.is_some()
            && self
                .watched_dir
                .as_ref()
                .is_some_and(|prev| normalize_watch_key(prev) == normalize_watch_key(&dir))
        {
            return Ok(());
        }
        self.watch_inner(dir, false)
    }

    /// Forces the OS directory watch handle for `dir` to be re-registered (used by explicit
    /// F5 / Refresh so any invalidated or missed directory handle is immediately recovered).
    pub fn rewatch(&mut self, dir: PathBuf) -> io::Result<()> {
        let dir = normalize_watch_target(&dir);
        if let Some(prev) = self.watched_dir.take()
            && let Some(backend) = self.backend.as_mut()
        {
            backend.unwatch_dir(&normalize_watch_key(&prev));
        }
        if let Ok(mut guard) = self.active_watches.lock() {
            guard.primary = None;
        }
        self.watch_inner(dir, true)
    }

    fn watch_inner(&mut self, dir: PathBuf, force_register: bool) -> io::Result<()> {
        self.ensure_initialized()?;

        if let Some(prev) = self.watched_dir.take() {
            let prev_key = normalize_watch_key(&prev);
            let still_in_extras = self
                .extra_dirs
                .iter()
                .any(|p| normalize_watch_key(p) == prev_key);
            if !still_in_extras
                && let Some(backend) = self.backend.as_mut()
            {
                backend.unwatch_dir(&prev_key);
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
        if force_register || !already_in_extras {
            let Some(backend) = self.backend.as_mut() else {
                return Err(io::Error::other("watcher backend not initialized"));
            };
            if let Err(err) = backend.watch_dir(&dir, dir_key) {
                if let Ok(mut guard) = self.active_watches.lock() {
                    guard.primary = None;
                }
                return Err(err);
            }
        }
        self.watched_dir = Some(dir);
        Ok(())
    }

    /// Synchronizes additional non-recursive directories to watch alongside the primary directory
    /// (for example, expanded outline folders in List view).
    pub fn set_extra_dirs(&mut self, dirs: Vec<PathBuf>) {
        let primary_key = self.watched_dir.as_deref().map(normalize_watch_key);
        let (desired, desired_keys) = dedup_extra_dirs(dirs, primary_key.as_deref());

        if desired.is_empty() && self.extra_dirs.is_empty() {
            return;
        }
        if !desired.is_empty() && self.ensure_initialized().is_err() {
            return;
        }

        let old_extras = std::mem::take(&mut self.extra_dirs);
        let mut kept_keys = HashSet::new();
        for old in old_extras {
            let key = normalize_watch_key(&old);
            if desired_keys.contains(&key) {
                kept_keys.insert(key);
                self.extra_dirs.push(old);
            } else {
                if primary_key.as_deref() != Some(key.as_str())
                    && let Some(backend) = self.backend.as_mut()
                {
                    backend.unwatch_dir(&key);
                }
                if let Some(tx) = &self.tx {
                    let _ = tx.send(DebounceMsg::Clear(old));
                }
            }
        }

        for dir in desired {
            let key = normalize_watch_key(&dir);
            if kept_keys.contains(&key) {
                continue;
            }
            if let Some(backend) = self.backend.as_mut()
                && backend.watch_dir(&dir, key).is_ok()
            {
                self.extra_dirs.push(dir);
            }
        }

        if let Ok(mut guard) = self.active_watches.lock() {
            guard.extras = self.extra_dirs.clone();
        }
    }

    /// Immediately unregisters all watched OS directory handles without blocking on `join()`.
    pub fn stop(&mut self) {
        self.watched_dir = None;
        self.extra_dirs.clear();
        if let Some(backend) = self.backend.as_mut() {
            backend.unwatch_all();
        }
        if let Ok(mut guard) = self.active_watches.lock() {
            guard.primary = None;
            guard.extras.clear();
        }
        if let Some(tx) = &self.tx {
            let _ = tx.send(DebounceMsg::ClearAll);
        }
    }

    fn ensure_initialized(&mut self) -> io::Result<()> {
        if self.backend.is_some() && self.tx.is_some() {
            return Ok(());
        }
        let Some(on_change) = self.on_change.take() else {
            return Err(io::Error::other("watcher callback unavailable"));
        };
        let on_delta = self.on_delta.take();
        let (tx, rx) = mpsc::channel::<DebounceMsg>();
        let debounce = self.debounce;
        let max_wait = (debounce * MAX_DEBOUNCE_FACTOR).max(Duration::from_millis(MIN_MAX_WAIT_MS));

        let tx_for_iocp = tx.clone();
        let backend = IocpWatcherEngine::new(Arc::new(move |ev| {
            let _ = tx_for_iocp.send(DebounceMsg::Iocp(ev));
        }));

        let active_for_loop = Arc::clone(&self.active_watches);
        let thread_handle = match thread::Builder::new()
            .name("nanofiles-watcher-debounce".into())
            .spawn(move || {
                debounce_loop(
                    rx,
                    debounce,
                    max_wait,
                    &active_for_loop,
                    &*on_change,
                    on_delta.as_deref(),
                );
            }) {
            Ok(h) => h,
            Err(err) => {
                return Err(io::Error::other(err.to_string()));
            }
        };

        self.tx = Some(tx);
        self.backend = Some(backend);
        self.handle = Some(thread_handle);
        Ok(())
    }
}

impl Drop for DebouncedDirWatcher {
    fn drop(&mut self) {
        self.stop();
        self.backend = None;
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
    on_change: &dyn Fn(PathBuf),
    on_delta: Option<&(dyn Fn(DirDeltaBatch) + Send + 'static)>,
) {
    let mut pending: HashMap<String, PendingDirBatch> = HashMap::new();

    loop {
        let next_deadline = pending.values().map(|b| b.deadline).min();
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
            Some(DebounceMsg::Iocp(ev)) => {
                ingest_iocp_event(&mut pending, ev, debounce, max_wait);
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

        flush_ready_batches(&mut pending, active_watches, on_change, on_delta);
    }
}

fn ingest_iocp_event(
    pending: &mut HashMap<String, PendingDirBatch>,
    event: IocpWatchEvent,
    debounce: Duration,
    max_wait: Duration,
) {
    let now = Instant::now();
    let (dir, incoming_ops, incoming_rescan) = match event {
        IocpWatchEvent::Delta {
            dir,
            ops,
            requires_rescan,
        } => (dir, ops, requires_rescan),
        IocpWatchEvent::Overflow { dir } => (dir, Vec::new(), true),
    };

    let key = normalize_watch_key(&dir);
    let batch = pending.entry(key).or_insert_with(|| PendingDirBatch {
        dir: dir.clone(),
        first_seen: now,
        deadline: now + debounce,
        ops: Vec::new(),
        requires_rescan: false,
    });
    batch.dir = dir;
    let cap = batch.first_seen + max_wait;
    batch.deadline = (now + debounce).min(cap);

    if incoming_rescan {
        batch.requires_rescan = true;
        batch.ops.clear();
        return;
    }
    if batch.requires_rescan {
        return;
    }

    for op in incoming_ops {
        coalesce_delta_op(&mut batch.ops, op);
        if batch.ops.len() > MAX_COALESCED_OPS {
            batch.requires_rescan = true;
            batch.ops.clear();
            break;
        }
    }
}

fn flush_ready_batches(
    pending: &mut HashMap<String, PendingDirBatch>,
    active_watches: &Arc<Mutex<ActiveWatches>>,
    on_change: &dyn Fn(PathBuf),
    on_delta: Option<&(dyn Fn(DirDeltaBatch) + Send + 'static)>,
) {
    let now = Instant::now();
    let ready_keys: Vec<String> = pending
        .iter()
        .filter(|(_, batch)| batch.deadline <= now)
        .map(|(k, _)| k.clone())
        .collect();

    for key in ready_keys {
        let Some(batch) = pending.remove(&key) else {
            continue;
        };
        let still_active = active_watches
            .lock()
            .ok()
            .is_some_and(|g| g.contains(&batch.dir));
        if !still_active {
            continue;
        }

        if let Some(delta_cb) = on_delta {
            let needs_full = batch.requires_rescan || batch.ops.is_empty();
            let dir_for_fallback = needs_full.then(|| batch.dir.clone());
            delta_cb(DirDeltaBatch {
                dir: batch.dir,
                ops: if needs_full { Vec::new() } else { batch.ops },
                requires_rescan: needs_full,
            });
            if let Some(fallback_dir) = dir_for_fallback {
                on_change(fallback_dir);
            }
        } else {
            on_change(batch.dir);
        }
    }
}

fn coalesce_delta_op(ops: &mut Vec<DirDeltaOp>, incoming: DirDeltaOp) {
    match incoming {
        DirDeltaOp::Upsert(entry) => {
            let target_key = normalize_watch_key(&entry.path);
            for existing in ops.iter_mut() {
                match existing {
                    DirDeltaOp::Upsert(prev) if normalize_watch_key(&prev.path) == target_key => {
                        *prev = entry;
                        return;
                    }
                    DirDeltaOp::Remove { path } if normalize_watch_key(path) == target_key => {
                        *existing = DirDeltaOp::Upsert(entry);
                        return;
                    }
                    DirDeltaOp::Rename { to, .. }
                        if normalize_watch_key(&to.path) == target_key =>
                    {
                        *to = entry;
                        return;
                    }
                    _ => {}
                }
            }
            ops.push(DirDeltaOp::Upsert(entry));
        }
        DirDeltaOp::Remove { path } => {
            let target_key = normalize_watch_key(&path);
            if let Some(idx) = ops.iter().position(|op| match op {
                DirDeltaOp::Upsert(e) => normalize_watch_key(&e.path) == target_key,
                DirDeltaOp::Remove { path: p } => normalize_watch_key(p) == target_key,
                DirDeltaOp::Rename { to, .. } => normalize_watch_key(&to.path) == target_key,
            }) {
                match &ops[idx] {
                    DirDeltaOp::Rename { from, .. } => {
                        let orig = from.clone();
                        ops[idx] = DirDeltaOp::Remove { path: orig };
                    }
                    DirDeltaOp::Upsert(_) | DirDeltaOp::Remove { .. } => {
                        ops[idx] = DirDeltaOp::Remove { path };
                    }
                }
                return;
            }
            ops.push(DirDeltaOp::Remove { path });
        }
        DirDeltaOp::Rename { from, to } => {
            let from_key = normalize_watch_key(&from);
            let to_key = normalize_watch_key(&to.path);

            // Drop any stale Remove/Upsert targeting the destination path.
            ops.retain(|op| match op {
                DirDeltaOp::Remove { path } => normalize_watch_key(path) != to_key,
                DirDeltaOp::Upsert(e) => normalize_watch_key(&e.path) != to_key,
                DirDeltaOp::Rename { .. } => true,
            });

            // Chain rename-of-rename (A -> B, B -> C => A -> C) or collapse Upsert(A) + Rename(A -> B).
            for existing in ops.iter_mut() {
                match existing {
                    DirDeltaOp::Rename {
                        to: prev_to,
                        ..
                    } if normalize_watch_key(&prev_to.path) == from_key => {
                        *prev_to = to;
                        return;
                    }
                    DirDeltaOp::Upsert(prev) if normalize_watch_key(&prev.path) == from_key => {
                        *existing = DirDeltaOp::Rename { from, to };
                        return;
                    }
                    _ => {}
                }
            }
            ops.push(DirDeltaOp::Rename { from, to });
        }
    }
}

fn dedup_extra_dirs(
    dirs: Vec<PathBuf>,
    primary_key: Option<&str>,
) -> (Vec<PathBuf>, HashSet<String>) {
    let mut desired = Vec::new();
    let mut desired_keys = HashSet::new();
    for dir in dirs {
        let dir = normalize_watch_target(&dir);
        let key = normalize_watch_key(&dir);
        if key.is_empty() || primary_key == Some(key.as_str()) {
            continue;
        }
        if desired_keys.insert(key) {
            desired.push(dir);
        }
    }
    (desired, desired_keys)
}

fn normalize_watch_key(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('/', "\\");
    let stripped = if raw
        .get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case(r"\\?\unc\"))
    {
        format!(r"\\{}", &raw[8..])
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        rest.to_owned()
    } else {
        raw
    };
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
