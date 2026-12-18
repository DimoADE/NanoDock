//! Debounced directory watcher backed by `notify = "8"`.
//!
//! Coalesces bursts of filesystem events (~180 ms), reuses a single `RecommendedWatcher` and
//! single resident debounce thread across directory switches (eliminating `join()` stalls),
//! and immediately unregisters the OS directory handle on `stop()`.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use notify::{Config, Event, RecommendedWatcher, RecursiveMode, Watcher};

/// Default debounce window for coalescing filesystem notifications.
pub const DEFAULT_DEBOUNCE_MS: u64 = 180;

/// Callback invoked whenever the watched directory experiences a coalesced change.
pub type WatchCallback = Box<dyn Fn(PathBuf) + Send + 'static>;

enum DebounceMsg {
    Event(PathBuf),
    Clear,
    Shutdown,
}

/// Dynamic single-directory debounced filesystem watcher reusing one OS watcher and one
/// resident debounce thread across directory switches.
pub struct DebouncedDirWatcher {
    debounce: Duration,
    callback: Option<WatchCallback>,
    watched_dir: Option<PathBuf>,
    active_dir: Arc<Mutex<Option<PathBuf>>>,
    watcher: Option<RecommendedWatcher>,
    tx: Option<mpsc::Sender<DebounceMsg>>,
    handle: Option<JoinHandle<()>>,
}

impl DebouncedDirWatcher {
    /// Creates a new inactive watcher with the default ~180 ms debounce window.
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
            active_dir: Arc::new(Mutex::new(None)),
            watcher: None,
            tx: None,
            handle: None,
        }
    }

    /// Returns the currently watched directory, if active.
    #[must_use]
    pub fn watched_dir(&self) -> Option<&Path> {
        self.watched_dir.as_deref()
    }

    /// Returns `true` when an OS directory watch handle is currently active.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.watched_dir.is_some()
    }

    /// Dynamically switches the watched directory by unwatching the previous path and watching
    /// `dir` on the existing `RecommendedWatcher` without stopping or joining the debounce thread.
    pub fn watch(&mut self, dir: PathBuf) -> io::Result<()> {
        if self.watched_dir.as_ref() == Some(&dir) {
            return Ok(());
        }
        self.ensure_initialized()?;

        if let Some(prev) = self.watched_dir.take()
            && let Some(w) = self.watcher.as_mut()
        {
            let _ = w.unwatch(&prev);
        }
        if let Ok(mut guard) = self.active_dir.lock() {
            *guard = Some(dir.clone());
        }
        if let Some(tx) = &self.tx {
            let _ = tx.send(DebounceMsg::Clear);
        }

        let Some(w) = self.watcher.as_mut() else {
            return Err(io::Error::other("watcher not initialized"));
        };
        if let Err(err) = w.watch(&dir, RecursiveMode::NonRecursive) {
            if let Ok(mut guard) = self.active_dir.lock() {
                *guard = None;
            }
            return Err(io::Error::other(err.to_string()));
        }
        self.watched_dir = Some(dir);
        Ok(())
    }

    /// Immediately unregisters the watched OS directory handle without blocking on thread `join()`.
    pub fn stop(&mut self) {
        if let Some(prev) = self.watched_dir.take()
            && let Some(w) = self.watcher.as_mut()
        {
            let _ = w.unwatch(&prev);
        }
        if let Ok(mut guard) = self.active_dir.lock() {
            *guard = None;
        }
        if let Some(tx) = &self.tx {
            let _ = tx.send(DebounceMsg::Clear);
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
        let active_for_notify = Arc::clone(&self.active_dir);
        let tx_for_notify = tx.clone();

        let raw_watcher = match RecommendedWatcher::new(
            move |res: notify::Result<Event>| {
                if let Ok(ev) = res
                    && !matches!(ev.kind, notify::EventKind::Access(_))
                    && let Ok(guard) = active_for_notify.lock()
                    && let Some(dir) = guard.as_ref()
                {
                    let _ = tx_for_notify.send(DebounceMsg::Event(dir.clone()));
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

        let active_for_loop = Arc::clone(&self.active_dir);
        let thread_handle = match thread::Builder::new()
            .name("nanofiles-watcher-debounce".into())
            .spawn(move || {
                debounce_loop(rx, debounce, &active_for_loop, &*cb);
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
    active_dir: &Arc<Mutex<Option<PathBuf>>>,
    callback: &dyn Fn(PathBuf),
) {
    let mut pending: Option<(PathBuf, Instant)> = None;

    loop {
        match pending {
            None => match rx.recv() {
                Ok(DebounceMsg::Event(dir)) => {
                    pending = Some((dir, Instant::now() + debounce));
                }
                Ok(DebounceMsg::Clear) => {}
                Ok(DebounceMsg::Shutdown) | Err(_) => break,
            },
            Some((ref dir, deadline)) => {
                let wait = deadline.saturating_duration_since(Instant::now());
                match rx.recv_timeout(wait) {
                    Ok(DebounceMsg::Event(next_dir)) => {
                        pending = Some((next_dir, Instant::now() + debounce));
                    }
                    Ok(DebounceMsg::Clear) => {
                        pending = None;
                    }
                    Ok(DebounceMsg::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        let notify_dir = dir.clone();
                        pending = None;
                        let still_active = active_dir
                            .lock()
                            .ok()
                            .is_some_and(|g| g.as_ref() == Some(&notify_dir));
                        if still_active {
                            callback(notify_dir);
                        }
                    }
                }
            }
        }
    }
}
