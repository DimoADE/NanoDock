//! NanoArchive runtime bridge: preferences snapshot, command dispatch, appearance sync, and IPC lifecycle.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use shell_archive::ExtractMode;

use super::types::ShellRuntime;

impl ShellRuntime {
    /// Returns a cloned snapshot of persisted `NanoArchivePreferences`.
    pub fn archive_preferences(&self) -> shell_win32::NanoArchivePreferences {
        self.stores.settings_store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .settings()
            .preferences
            .archive
            .clone()
    }

    /// Opens NanoArchive with an optional initial archive path (or Hub when `None`).
    #[allow(dead_code)]
    pub fn open_archive_window(&self, initial_path: Option<PathBuf>) {
        if let Some(cb) = OnceLock::get(&self.hooks.archive_open_cb) {
            cb(initial_path);
        }
    }

    /// Opens the NanoArchive Hub workspace window.
    pub fn open_archive_hub(&self) {
        self.open_archive_window(None);
    }

    /// Opens NanoArchive with `archive_path` loaded and the right-side Smart Extract drawer open
    /// so users can preview archive entries, adjust destination/options, and watch live progress.
    #[allow(dead_code)]
    pub fn open_archive_smart_extract(&self, archive_path: PathBuf) {
        if let Some(cb) = OnceLock::get(&self.hooks.archive_smart_extract_cb) {
            cb(archive_path);
        } else {
            self.open_archive_window(Some(archive_path));
        }
    }

    /// Opens the NanoArchive "New / Add to Archive" wizard prefilled with `sources`.
    #[allow(dead_code)]
    pub fn open_archive_compress_wizard(&self, sources: Vec<PathBuf>) {
        if let Some(cb) = OnceLock::get(&self.hooks.archive_compress_wizard_cb) {
            cb(sources);
        }
    }

    /// Triggers Smart Extract on `archive_path` with the compact Silent Operation HUD.
    #[allow(dead_code)]
    pub fn trigger_archive_extract_smart(&self, archive_path: PathBuf) {
        self.trigger_archive_extract_mode(archive_path, ExtractMode::Smart, None);
    }

    /// Triggers archive extraction with an explicit [`ExtractMode`] and optional destination folder.
    #[allow(dead_code)]
    pub fn trigger_archive_extract_mode(
        &self,
        archive_path: PathBuf,
        mode: ExtractMode,
        dest: Option<PathBuf>,
    ) {
        if let Some(cb) = OnceLock::get(&self.hooks.archive_extract_cb) {
            cb(archive_path, mode, dest);
        }
    }

    /// Triggers quick one-click compression (`ZIP` or `7z`) with the compact Silent Operation HUD.
    #[allow(dead_code)]
    pub fn trigger_archive_quick_compress(&self, sources: Vec<PathBuf>, use_7z: bool) {
        if let Some(cb) = OnceLock::get(&self.hooks.archive_quick_compress_cb) {
            cb(sources, use_7z);
        }
    }

    /// Triggers full archive integrity verification and displays the Test Report sheet.
    #[allow(dead_code)]
    pub fn trigger_archive_test(&self, archive_path: PathBuf) {
        if let Some(cb) = OnceLock::get(&self.hooks.archive_test_cb) {
            cb(archive_path);
        }
    }

    /// Pushes updated `NanoArchivePreferences` to the mounted NanoArchive controller and
    /// broadcasts the enabled state to all live NanoFiles windows.
    pub fn sync_archive_prefs(&self, prefs: &shell_win32::NanoArchivePreferences) {
        if let Some(cb) = OnceLock::get(&self.hooks.archive_prefs_sync_cb) {
            cb(prefs);
        }
        if let Some(cb) = OnceLock::get(&self.hooks.files_archive_enabled_sync_cb) {
            cb(prefs.enabled);
        }
    }

    /// Synchronizes theme, Reduce Transparency, locale, and sidebar presentation into NanoArchive.
    pub fn sync_archive_appearance(&self) {
        if let Some(cb) = OnceLock::get(&self.hooks.archive_appearance_sync_cb) {
            let tiled = self
                .stores.settings_store
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .settings()
                .preferences
                .tiled_sidebar;
            cb(
                self.effective_dark_theme(),
                self.effective_reduce_transparency(),
                self.locale(),
                tiled,
            );
        }
    }

    /// Stores the live NanoArchive IPC server guard so it is cleanly shut down on exit.
    #[allow(dead_code)]
    pub fn set_archive_ipc_server(&self, server: Arc<dyn std::any::Any + Send + Sync>) {
        if let Ok(mut slot) = self.hooks.archive_ipc_server.lock() {
            *slot = Some(server);
        }
    }

    /// Stops the NanoArchive IPC server and tears down active temp-edit watchers cleanly.
    pub fn shutdown_archive_services(&self) {
        if let Ok(mut slot) = self.hooks.archive_ipc_server.lock() {
            slot.take();
        }
        if let Some(cb) = OnceLock::get(&self.hooks.archive_shutdown_cb) {
            cb();
        }
    }
}
