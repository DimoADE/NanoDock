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
        self.stores.settings_snapshot_cache.load_full()
    }

    /// Returns a cloned snapshot of the current persisted [`ShellSettings`] without acquiring
    /// `settings_store`'s mutex.
    #[inline]
    pub(crate) fn settings_snapshot(&self) -> ShellSettings {
        (**self.stores.settings_snapshot_cache.load()).clone()
    }

    /// Flushes any pending debounced `settings.json` writes synchronously (e.g. during shutdown).
    pub(crate) fn flush_settings_store(&self) {
        if let Ok(store) = self.stores.settings_store.lock() {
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
            .stores.settings_store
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
        self.stores
            .settings_snapshot_cache
            .store(Arc::new(saved.clone()));
        let pure_cfg = Arc::new(saved.to_pure_config());
        self.feature_registry.broadcast_settings(&pure_cfg);
        if wrote_synchronously {
            self.record_self_settings_write();
        }
        Ok(SettingsCommit {
            previous,
            saved,
            changed: true,
        })
    }

    /// Returns a cloneable non-blocking sender for submitting strongly-typed [`nano_shell_api::AppCommand`]s.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn command_sender(&self) -> crate::app::command_bus::AppCommandSender {
        self.command_bus.sender()
    }

    /// Returns the shared Layer 2 microkernel [`nano_shell_api::FeatureRegistry`].
    #[cfg(test)]
    #[must_use]
    pub(crate) fn feature_registry(&self) -> &Arc<nano_shell_api::FeatureRegistry> {
        &self.feature_registry
    }

    /// Non-blocking batch drain of queued [`nano_shell_api::AppCommand`]s into `feature_registry`.
    pub(crate) fn drain_app_commands(
        &self,
        max_batch: usize,
    ) -> crate::app::command_bus::DrainReport {
        let sender = self.command_bus.sender();
        let pure_settings = Arc::new(self.settings_arc().to_pure_config());
        let topology = Arc::new(self.api_display_topology());
        let ctx = nano_shell_api::FeatureRuntimeCtx::new(pure_settings, self.locale(), topology)
            .with_dispatcher(sender.into_dispatch_fn());
        self.command_bus
            .drain_into(&self.feature_registry, &ctx, max_batch)
    }

    fn api_display_topology(&self) -> nano_shell_api::DisplayTopology {
        let topo = self.current_monitor_topology();
        let primary_id = self.primary_monitor_id();
        let displays = topo
            .monitors()
            .iter()
            .map(|d| nano_shell_api::DisplayInfo {
                id: format!("hmonitor:{}", d.hmonitor),
                primary: d.is_primary || d.hmonitor == primary_id,
                scale: d.metrics.scale,
                bounds_px: nano_shell_api::DisplayRect {
                    x: d.metrics.origin_phys.0,
                    y: d.metrics.origin_phys.1,
                    width: d.metrics.size_phys.0.max(0) as u32,
                    height: d.metrics.size_phys.1.max(0) as u32,
                },
                work_area_px: nano_shell_api::DisplayRect {
                    x: d.metrics.work_rect_px.0,
                    y: d.metrics.work_rect_px.1,
                    width: (d.metrics.work_rect_px.2 - d.metrics.work_rect_px.0).max(0) as u32,
                    height: (d.metrics.work_rect_px.3 - d.metrics.work_rect_px.1).max(0) as u32,
                },
            })
            .collect();
        nano_shell_api::DisplayTopology {
            generation: 0,
            displays,
        }
    }

    /// Broadcasts the latest committed [`ShellSettings`] snapshot to all registered features.
    pub(crate) fn broadcast_feature_settings(&self) {
        let pure_cfg = Arc::new(self.settings_arc().to_pure_config());
        self.feature_registry.broadcast_settings(&pure_cfg);
    }

    /// Shuts down all registered microkernel features in strict reverse registration order.
    pub(crate) fn shutdown_feature_registry(&self) {
        self.feature_registry.shutdown_all();
    }
}
