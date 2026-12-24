//! Centralized settings commit gateway on `ShellRuntime`.
//!
//! Ensures every settings mutation normalizes, schedules coalesced background persistence via
//! `ShellSettingsStore::update_debounced` (zero synchronous UI-thread disk I/O on normal paths),
//! and exposes an explicit flush hook for deterministic shutdown teardown.

use std::sync::Arc;

use shell_win32::ShellSettings;

use super::types::ShellRuntime;

/// Outcome of a single atomic settings transaction through [`ShellRuntime`].
pub(crate) struct SettingsCommit {
    #[allow(dead_code)]
    pub previous: ShellSettings,
    pub saved: ShellSettings,
    pub changed: bool,
}

impl ShellRuntime {
    /// Lock-free hot-path read of the latest committed [`ShellSettings`] via `ArcSwap`.
    #[inline]
    pub(crate) fn settings_arc(&self) -> Arc<ShellSettings> {
        self.settings_snapshot_cache.load_full()
    }

    /// Returns a cloned snapshot of the current persisted [`ShellSettings`] without acquiring
    /// `settings_store`'s mutex.
    #[inline]
    pub(crate) fn settings_snapshot(&self) -> ShellSettings {
        (**self.settings_snapshot_cache.load()).clone()
    }

    /// Flushes any pending debounced `settings.json` writes synchronously (e.g. during shutdown).
    pub(crate) fn flush_settings_store(&self) {
        if let Ok(store) = self.settings_store.lock() {
            let _ = store.flush();
        }
        self.record_self_settings_write();
    }

    /// Commits a settings mutation through the single store lock.
    ///
    /// In live desktop mode (`!self.is_headless`), schedules debounced background persistence
    /// (`200 ms` coalescing) without blocking the UI thread; if the target path is known
    /// unwritable, persistence fails immediately and neither the store nor caller runtime state
    /// is modified. In headless snapshot mode (`self.is_headless`), the mutation updates the
    /// in-memory store without touching the user's real `%APPDATA%` file.
    pub(crate) fn commit_settings(
        &self,
        mutate: impl FnOnce(&mut ShellSettings),
    ) -> Result<SettingsCommit, String> {
        self.commit_settings_inner(!self.is_headless, mutate)
    }

    /// Commits a settings mutation and always persists to the backing store file.
    ///
    /// Use for call sites (and tests) that explicitly persist to their configured
    /// `ShellSettingsStore` path regardless of `self.is_headless`.
    pub(crate) fn commit_settings_persisted(
        &self,
        mutate: impl FnOnce(&mut ShellSettings),
    ) -> Result<SettingsCommit, String> {
        self.commit_settings_inner(true, mutate)
    }

    fn commit_settings_inner(
        &self,
        persist_to_disk: bool,
        mutate: impl FnOnce(&mut ShellSettings),
    ) -> Result<SettingsCommit, String> {
        let mut store = self
            .settings_store
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let previous = store.settings().clone();
        let mut next = previous.clone();
        mutate(&mut next);
        let next = next.normalized();
        if next == previous {
            return Ok(SettingsCommit {
                previous,
                saved: next,
                changed: false,
            });
        }
        let wrote_synchronously = if persist_to_disk {
            store.update_debounced(next).map_err(|err| err.to_string())?;
            !store.has_pending_write()
        } else {
            *store.settings_mut() = next;
            false
        };
        let saved = store.settings().clone();
        drop(store);
        self.settings_snapshot_cache.store(Arc::new(saved.clone()));
        if wrote_synchronously {
            self.record_self_settings_write();
        }
        Ok(SettingsCommit {
            previous,
            saved,
            changed: true,
        })
    }
}
