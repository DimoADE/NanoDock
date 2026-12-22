//! Thread-safe [`LiveActivityBus`] tracking active long-running ecosystem tasks
//! (NanoArchive compress/extract, NanoFiles copy, NanoDock update, NanoAppManager cleanup)
//! for NanoIsland's live progress rings and cancellation buttons.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use shell_island_core::LiveActivityEntry;

/// Maximum concurrent live activity rings retained in the bus to bound UI & memory usage.
const MAX_LIVE_ACTIVITIES: usize = 16;

type CancelHandler = Arc<dyn Fn() + Send + Sync>;
type ChangeListener = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
struct LiveActivityState {
    entries: Vec<LiveActivityEntry>,
    cancel_handlers: HashMap<String, CancelHandler>,
    revision: u64,
    on_change: Option<ChangeListener>,
}

/// Thread-safe event bus for real-time progress rings across NanoDock ecosystem services.
#[derive(Default)]
pub(crate) struct LiveActivityBus {
    state: Mutex<LiveActivityState>,
}

impl LiveActivityBus {
    /// Creates an empty [`LiveActivityBus`] with zero background threads.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Registers an optional change listener invoked (outside the bus lock) whenever entries mutate.
    pub(crate) fn set_on_change<F>(&self, listener: F)
    where
        F: Fn() + Send + Sync + 'static,
    {
        let mut st = self.lock_state();
        st.on_change = Some(Arc::new(listener));
    }

    /// Inserts or updates a live activity progress ring (`progress_01` is sanitized to `0.0..=1.0`).
    pub(crate) fn upsert_activity(&self, mut entry: LiveActivityEntry) {
        let id = entry.task_id.trim();
        if id.is_empty() {
            return;
        }
        if id.len() != entry.task_id.len() {
            entry.task_id = id.to_owned();
        }
        entry.progress_01 = if entry.progress_01.is_finite() {
            entry.progress_01.clamp(0.0, 1.0)
        } else {
            0.0
        };

        let listener = {
            let mut st = self.lock_state();
            if let Some(existing) = st
                .entries
                .iter_mut()
                .find(|item| item.task_id == entry.task_id)
            {
                *existing = entry;
            } else {
                if st.entries.len() >= MAX_LIVE_ACTIVITIES {
                    let evicted = st.entries.remove(0);
                    st.cancel_handlers.remove(&evicted.task_id);
                }
                st.entries.push(entry);
            }
            st.revision = st.revision.wrapping_add(1);
            st.on_change.clone()
        };
        if let Some(cb) = listener {
            cb();
        }
    }

    /// Marks `task_id` finished, removing its progress ring and releasing any cancel handler.
    pub(crate) fn finish_activity(&self, task_id: &str) -> bool {
        let key = task_id.trim();
        if key.is_empty() {
            return false;
        }
        let (removed, listener) = {
            let mut st = self.lock_state();
            let before = st.entries.len();
            st.entries.retain(|item| item.task_id != key);
            let handler_existed = st.cancel_handlers.remove(key).is_some();
            let changed = st.entries.len() < before || handler_existed;
            if changed {
                st.revision = st.revision.wrapping_add(1);
            }
            (changed, changed.then(|| st.on_change.clone()).flatten())
        };
        if let Some(cb) = listener {
            cb();
        }
        removed
    }

    /// Registers a cooperative cancellation callback for `task_id`.
    pub(crate) fn register_cancel_handler<F>(&self, task_id: impl Into<String>, handler: F)
    where
        F: Fn() + Send + Sync + 'static,
    {
        let key = task_id.into();
        let trimmed = key.trim();
        if trimmed.is_empty() {
            return;
        }
        let mut st = self.lock_state();
        st.cancel_handlers
            .insert(trimmed.to_owned(), Arc::new(handler));
    }

    /// Invokes any registered cancel handler for `task_id` (outside the bus lock) and removes
    /// the entry from active live activities. Returns `true` if a matching task was cancelled.
    pub(crate) fn cancel_activity(&self, task_id: &str) -> bool {
        let key = task_id.trim();
        if key.is_empty() {
            return false;
        }
        let (handler, removed, listener) = {
            let mut st = self.lock_state();
            let handler = st.cancel_handlers.remove(key);
            let mut existed = false;
            if let Some(pos) = st.entries.iter().position(|item| item.task_id == key)
                && (handler.is_some() || st.entries[pos].cancellable)
            {
                st.entries.remove(pos);
                existed = true;
            }
            let acted = handler.is_some() || existed;
            if acted {
                st.revision = st.revision.wrapping_add(1);
            }
            (handler, acted, acted.then(|| st.on_change.clone()).flatten())
        };
        if let Some(cancel_fn) = handler {
            cancel_fn();
        }
        if let Some(cb) = listener {
            cb();
        }
        removed
    }

    /// Returns a cloned read-only snapshot of all currently active live activities.
    pub(crate) fn snapshot(&self) -> Vec<LiveActivityEntry> {
        self.lock_state().entries.clone()
    }

    /// Clears every active entry and cancel handler (invoked during shell shutdown).
    pub(crate) fn clear(&self) {
        let listener = {
            let mut st = self.lock_state();
            if st.entries.is_empty() && st.cancel_handlers.is_empty() {
                return;
            }
            st.entries.clear();
            st.cancel_handlers.clear();
            st.revision = st.revision.wrapping_add(1);
            st.on_change.clone()
        };
        if let Some(cb) = listener {
            cb();
        }
    }

    /// Monotonic revision counter incremented on every state mutation.
    #[cfg(test)]
    pub(crate) fn revision(&self) -> u64 {
        self.lock_state().revision
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, LiveActivityState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
