//! TTL-bounded asynchronous cache for Electron/Win32 tray icon IDs.
//!
//! Eliminates blocking 257-call `Shell_NotifyIconGetRect` cross-process RPC scans on the
//! hot click/activation path by serving fresh hits in O(1), serving stale hits non-blockingly
//! while refreshing in the background, and deduplicating concurrent probes per `HWND`.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Default cache entry lifetime for discovered tray icon IDs.
pub const DEFAULT_TRAY_ICON_CACHE_TTL: Duration = Duration::from_secs(60);

const MAX_TRAY_ICON_CACHE_ENTRIES: usize = 32;

#[derive(Debug, Clone)]
struct TrayIconCacheEntry {
    ids: Vec<u32>,
    updated_at: Instant,
}

#[derive(Debug, Default)]
struct TrayIconCacheState {
    entries: HashMap<isize, TrayIconCacheEntry>,
    in_flight: HashSet<isize>,
}

/// Thread-safe, TTL-bounded cache that performs tray icon ID discovery asynchronously on a
/// background worker thread with per-`HWND` in-flight deduplication.
#[derive(Debug, Clone)]
pub struct TrayIconIdCache {
    ttl: Duration,
    state: Arc<Mutex<TrayIconCacheState>>,
}

impl Default for TrayIconIdCache {
    fn default() -> Self {
        Self::new(DEFAULT_TRAY_ICON_CACHE_TTL)
    }
}

impl TrayIconIdCache {
    /// Creates a new cache with the given entry TTL.
    pub fn new(ttl: Duration) -> Self {
        Self {
            ttl,
            state: Arc::new(Mutex::new(TrayIconCacheState::default())),
        }
    }

    /// Returns fresh cached icon IDs in O(1) without launching a probe.
    ///
    /// On cache miss or TTL expiration, spawns a deduplicated background probe thread running
    /// `probe_fn(host_hwnd)` and returns immediately with either the previously known stale IDs
    /// (for non-blocking best-effort activation) or `None` on cold miss.
    pub fn try_get_cached_or_trigger_async_probe<F>(
        &self,
        host_hwnd: isize,
        probe_fn: F,
    ) -> Option<Vec<u32>>
    where
        F: FnOnce(isize) -> Vec<u32> + Send + 'static,
    {
        if host_hwnd == 0 {
            return None;
        }

        let (stale_ids, should_spawn) = {
            let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(entry) = st.entries.get(&host_hwnd) {
                if entry.updated_at.elapsed() < self.ttl {
                    return Some(entry.ids.clone());
                }
                let stale = Some(entry.ids.clone());
                let spawn = st.in_flight.insert(host_hwnd);
                (stale, spawn)
            } else {
                let spawn = st.in_flight.insert(host_hwnd);
                (None, spawn)
            }
        };

        if should_spawn {
            let state = Arc::clone(&self.state);
            let ttl = self.ttl;
            let spawn_res = std::thread::Builder::new()
                .name("sense-tray-probe".to_owned())
                .spawn(move || {
                    let _guard = InFlightGuard {
                        state: Arc::clone(&state),
                        host_hwnd,
                    };
                    let ids = probe_fn(host_hwnd);
                    let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                    insert_bounded_entry(&mut st.entries, host_hwnd, ids, ttl);
                });
            if spawn_res.is_err() {
                let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                st.in_flight.remove(&host_hwnd);
            }
        }

        stale_ids
    }

    /// Removes a cached entry (for example if posting to a stale icon ID fails).
    pub fn invalidate(&self, host_hwnd: isize) {
        let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        st.entries.remove(&host_hwnd);
    }

    /// Reports whether an asynchronous probe for `host_hwnd` is currently running.
    pub fn is_in_flight(&self, host_hwnd: isize) -> bool {
        let st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        st.in_flight.contains(&host_hwnd)
    }

    /// Returns the number of cached `HWND` entries.
    pub fn len(&self) -> usize {
        let st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        st.entries.len()
    }

    /// Returns `true` when no `HWND` entries are cached.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

struct InFlightGuard {
    state: Arc<Mutex<TrayIconCacheState>>,
    host_hwnd: isize,
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        st.in_flight.remove(&self.host_hwnd);
    }
}

fn insert_bounded_entry(
    entries: &mut HashMap<isize, TrayIconCacheEntry>,
    host_hwnd: isize,
    ids: Vec<u32>,
    ttl: Duration,
) {
    if !entries.contains_key(&host_hwnd) && entries.len() >= MAX_TRAY_ICON_CACHE_ENTRIES {
        entries.retain(|_, v| v.updated_at.elapsed() < ttl);
        if entries.len() >= MAX_TRAY_ICON_CACHE_ENTRIES
            && let Some(oldest_key) = entries
                .iter()
                .min_by_key(|(_, v)| v.updated_at)
                .map(|(k, _)| *k)
        {
            entries.remove(&oldest_key);
        }
    }
    entries.insert(
        host_hwnd,
        TrayIconCacheEntry {
            ids,
            updated_at: Instant::now(),
        },
    );
}
