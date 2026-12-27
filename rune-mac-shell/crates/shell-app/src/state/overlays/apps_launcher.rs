//! Apps Launcher window handle coordination, toggling, idle icon trim, and recent-launch history.

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};

use rune::AppHandle;
use shell_ui::AppsLauncherState;
use shell_win32::{AppsRecentRecord, MonitorMetrics};

use crate::state::runtime::{AppsLauncherToggleFn, ShellRuntime, SurfaceWakeFn};
use crate::watchdog::monotonic_now_ms;

thread_local! {
    static IN_APPS_LAUNCHER_UPDATE: Cell<bool> = const { Cell::new(false) };
    static PENDING_APPS_LAUNCHER_TX_RESIZE: Cell<Option<(f32, f32)>> = const { Cell::new(None) };
}

static LAUNCHPAD_LAYOUT_CACHE_EPOCH: AtomicU64 = AtomicU64::new(0);

#[inline]
#[allow(dead_code)]
pub(crate) fn launchpad_layout_cache_epoch() -> u64 {
    LAUNCHPAD_LAYOUT_CACHE_EPOCH.load(Ordering::Acquire)
}

#[inline]
#[allow(dead_code)]
pub(crate) fn bump_launchpad_layout_cache_epoch() {
    LAUNCHPAD_LAYOUT_CACHE_EPOCH.fetch_add(1, Ordering::AcqRel);
}

/// Keep the first two pages and common folder preview tiles warm in RAM across 60s idle trims
/// so reopening Launchpad after idle never falls back to cold disk/COM hydration.
pub const APPS_LAUNCHER_IDLE_RETAIN_ICONS: usize = 80;
pub const APPS_LAUNCHER_IDLE_TRIM_DELAY_MS: u64 = 60_000;

impl ShellRuntime {
    /// Publishes whether the Apps Launcher overlay is currently open, cancelling any pending
    /// idle icon cache trim on open and arming a one-shot delayed trim on close.
    pub fn set_apps_launcher_open(&self, open: bool) {
        self.core_flags
            .apps_launcher_open
            .store(open, Ordering::Release);
        shell_win32::WinStartMenuHook::set_start_menu_open(open);
        if open {
            self.core_flags
                .apps_launcher_idle_trim_due_ms
                .store(0, Ordering::Release);
        } else {
            let deadline = monotonic_now_ms()
                .saturating_add(APPS_LAUNCHER_IDLE_TRIM_DELAY_MS)
                .max(1);
            self.core_flags
                .apps_launcher_idle_trim_due_ms
                .store(deadline, Ordering::Release);
        }
    }

    /// Marks the Apps Launcher logically closing while keeping `WinStartMenuHook` / out-of-process
    /// relay armed until the overlay HWND actually hides (preventing native Start Menu leaks on
    /// fast Win taps during the close animation).
    pub fn set_apps_launcher_closing(&self) {
        self.core_flags
            .apps_launcher_open
            .store(false, Ordering::Release);
        let deadline = monotonic_now_ms()
            .saturating_add(APPS_LAUNCHER_IDLE_TRIM_DELAY_MS)
            .max(1);
        self.core_flags
            .apps_launcher_idle_trim_due_ms
            .store(deadline, Ordering::Release);
    }

    /// Mirrors physical overlay surface visibility to `WinStartMenuHook` / `--win-key-relay`.
    #[inline]
    pub fn set_apps_launcher_surface_visible(&self, visible: bool) {
        shell_win32::WinStartMenuHook::set_start_menu_open(visible);
    }

    /// Returns `true` while the Apps Launcher overlay is open.
    #[inline]
    pub fn is_apps_launcher_open(&self) -> bool {
        self.core_flags.apps_launcher_open.load(Ordering::Acquire)
    }

    /// Trims the in-memory Apps Launcher icon LRU down to `retain` most-recently-used entries
    /// (no-op while the Apps Launcher is open), returning the number of evicted entries.
    pub fn trim_launcher_icons_for_idle(&self, retain: usize) -> usize {
        if self.is_apps_launcher_open() {
            return 0;
        }
        self.icon_store.trim_launcher_icons_to(retain)
    }

    /// Clears cached Spotlight search result icons if Spotlight is currently closed.
    /// Returns `true` when Spotlight was closed and its icon cache was cleared.
    pub fn evict_idle_spotlight_icons_if_closed(&self) -> bool {
        if self.spotlight_hwnd() != 0 {
            return false;
        }
        self.icon_store.clear_spotlight_icons();
        true
    }

    /// Executes the scheduled idle Apps Launcher icon trim once its delay has elapsed and the
    /// Launcher remains closed. Also evicts unused Spotlight search result icons when Spotlight
    /// is closed and invokes the UI-thread idle GPU resource release hook.
    ///
    /// Returns `Some(evicted_launcher_icons)` when the idle trim ran, or `None` when not due.
    pub fn poll_due_apps_launcher_icon_trim(&self) -> Option<usize> {
        if self.is_apps_launcher_open() {
            self.core_flags
                .apps_launcher_idle_trim_due_ms
                .store(0, Ordering::Release);
            return None;
        }
        let deadline = self
            .core_flags
            .apps_launcher_idle_trim_due_ms
            .load(Ordering::Acquire);
        if deadline == 0 || monotonic_now_ms() < deadline {
            return None;
        }
        if self
            .core_flags
            .apps_launcher_idle_trim_due_ms
            .compare_exchange(deadline, 0, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return None;
        }
        let evicted = self.trim_launcher_icons_for_idle(APPS_LAUNCHER_IDLE_RETAIN_ICONS);
        self.icon_store.trim_async_loader_mem_lru(0);
        let _ = self.evict_idle_spotlight_icons_if_closed();
        self.trigger_apps_launcher_idle_release();
        Some(evicted)
    }

    /// Installs a UI-thread callback invoked when the 60s idle Apps Launcher trim triggers so
    /// lingering GPU surfaces and session icon handles are released cleanly.
    pub fn set_apps_launcher_idle_release(&self, cb: SurfaceWakeFn) {
        *self
            .core_callbacks
            .apps_launcher_idle_release_cb
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(cb);
    }

    fn trigger_apps_launcher_idle_release(&self) {
        let cb = self
            .core_callbacks
            .apps_launcher_idle_release_cb
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(release) = cb {
            release();
        }
    }

    #[cfg(test)]
    pub(in crate::state) fn force_apps_launcher_idle_trim_due_now(&self) {
        self.core_flags
            .apps_launcher_idle_trim_due_ms
            .store(1, Ordering::Release);
    }
    pub(crate) fn set_apps_launcher_refresh(&self, cb: SurfaceWakeFn) {
        *self.core_callbacks.apps_launcher_refresh_cb.lock().unwrap_or_else(|e| e.into_inner()) = Some(cb);
    }

    pub(crate) fn refresh_apps_launcher(&self) {
        let cb = self.core_callbacks.apps_launcher_refresh_cb.lock()
            .unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(refresh) = cb {
            refresh();
        }
    }

    /// Binds the dedicated `"apps_launcher"` Rune `AppHandle<AppsLauncherState>` once constructed.
    #[allow(dead_code)]
    pub fn set_apps_launcher_handle(&self, handle: AppHandle<AppsLauncherState>) {
        *self
            .windows.apps_launcher_handle
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(handle);
    }

    /// Installs the UI-thread callback invoked when the `rune:apps` Dock icon is clicked or
    /// right-click `"apps:open"` is dispatched (opens fullscreen Launchpad).
    #[allow(dead_code)]
    pub fn set_apps_launcher_toggle(&self, cb: AppsLauncherToggleFn) {
        *self
            .apps_launcher_toggle_cb
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(cb);
    }

    /// Installs the UI-thread callback invoked when the solo `Win` key toggles the Nano Start Menu.
    #[allow(dead_code)]
    pub fn set_start_menu_toggle(&self, cb: AppsLauncherToggleFn) {
        *self
            .start_menu_toggle_cb
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(cb);
    }

    /// Installs a lock-free close hook dismissing an open Apps Launcher when another modal/menu
    /// surface (`MenuBar`, `Win+X`, `Spotlight`) opens.
    pub fn set_apps_launcher_close(&self, cb: SurfaceWakeFn) {
        *self
            .core_callbacks
            .apps_launcher_close_cb
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(cb);
    }

    /// Dismisses the Apps Launcher if currently open (no-op when closed).
    pub fn close_apps_launcher(&self) {
        let cb = self
            .core_callbacks
            .apps_launcher_close_cb
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .cloned();
        if let Some(cb) = cb {
            cb();
        }
    }

    /// Toggles fullscreen Launchpad on the triggering display.
    pub fn toggle_apps_launcher(&self, monitor: Option<MonitorMetrics>) {
        let cb = self
            .apps_launcher_toggle_cb
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .cloned();
        if let Some(cb) = cb {
            cb(monitor);
        }
    }

    /// Toggles the floating Nano Start Menu centered above the Dock on the triggering display.
    pub fn toggle_start_menu(&self, monitor: Option<MonitorMetrics>) {
        let cb = self
            .start_menu_toggle_cb
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .cloned();
        if let Some(cb) = cb {
            cb(monitor);
        }
    }

    /// Queues a state update onto the `"apps_launcher"` Rune window handle if bound.
    #[allow(dead_code)]
    pub fn update_apps_launcher<F>(&self, f: F)
    where
        F: FnOnce(&mut AppsLauncherState) + Send + 'static,
    {
        let handle = self
            .windows.apps_launcher_handle
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(h) = handle {
            h.update(move |state, tx| {
                struct UpdateScopeGuard {
                    prev: bool,
                }
                impl Drop for UpdateScopeGuard {
                    fn drop(&mut self) {
                        IN_APPS_LAUNCHER_UPDATE.with(|cell| cell.set(self.prev));
                    }
                }
                let prev = IN_APPS_LAUNCHER_UPDATE.with(|cell| cell.replace(true));
                let _guard = UpdateScopeGuard { prev };
                if !prev {
                    PENDING_APPS_LAUNCHER_TX_RESIZE.with(|cell| cell.set(None));
                }
                f(state);
                if let Some(size_dip) = PENDING_APPS_LAUNCHER_TX_RESIZE.with(|cell| cell.take()) {
                    tx.resize_window_instant(size_dip);
                }
            });
        }
    }

    #[allow(dead_code)]
    pub fn open_apps_launcher_window(&self) {
        if let Some(h) = self
            .windows.apps_launcher_handle
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            // Use `show()` (`Reveal::Show`) instead of `open()` (`Reveal::Open`) so winit's
            // `force_window_active` never injects synthetic `VK_LMENU | KEYEVENTF_EXTENDEDKEY`
            // keystrokes; `AppsLauncherController::on_frame_drawn` acquires foreground focus
            // cleanly via `acquire_overlay_foreground_focus` right after Frame 0 uncloaks.
            h.show();
        }
    }

    #[allow(dead_code)]
    pub fn open_apps_launcher_window_at(&self, pos_px: (i32, i32)) {
        if let Some(h) = self
            .windows.apps_launcher_handle
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            h.set_position(pos_px);
            h.show();
        }
    }

    /// Synchronizes the target logical window size (`Tx::resize_window_instant`) and physical
    /// origin (`AppHandle::set_position`) BEFORE `AppHandle::show()` creates the lazily allocated
    /// HWND + DX12 SwapChain, eliminating the cold double SwapChain resize when opening fullscreen
    /// Launchpad or switching between Floating Start Menu and Fullscreen Launchpad.
    pub fn open_apps_launcher_window_with_geometry(
        &self,
        pos_px: (i32, i32),
        size_dip: (f32, f32),
    ) {
        if let Some(h) = self
            .windows.apps_launcher_handle
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            if IN_APPS_LAUNCHER_UPDATE.with(Cell::get) {
                PENDING_APPS_LAUNCHER_TX_RESIZE.with(|cell| cell.set(Some(size_dip)));
            } else {
                h.update(move |_, tx| {
                    tx.resize_window_instant(size_dip);
                });
            }
            h.set_position(pos_px);
            h.show();
        }
    }

    /// Triggers a non-activating, cloaked background creation of the `"apps_launcher"` HWND +
    /// DX12 SwapChain (`Reveal::Show`, `reveal_focus == false`), which `attach_hwnd` immediately
    /// settles into `Life::Hidden` (`0 FPS / 0% CPU`) so the very first Launchpad open is warm.
    #[allow(dead_code)]
    pub fn prewarm_apps_launcher_window(&self) {
        if let Some(h) = self
            .windows.apps_launcher_handle
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            h.show();
        }
    }

    #[allow(dead_code)]
    pub fn wake_apps_launcher_window(&self) {
        if let Some(h) = self
            .windows.apps_launcher_handle
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            h.wake();
        }
    }

    #[allow(dead_code)]
    pub fn hide_apps_launcher_window(&self) {
        if let Some(h) = self
            .windows.apps_launcher_handle
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            h.hide();
        }
    }

    /// Returns a cloned snapshot of recently launched Apps Launcher records (MRU, max 6).
    #[allow(dead_code)]
    pub fn apps_recent_records(&self) -> Vec<AppsRecentRecord> {
        self.stores.apps_recent_store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .items()
            .to_vec()
    }

    /// Records a newly launched application in `apps_recent.json` (atomic write strictly on launch).
    #[allow(dead_code)]
    pub fn record_apps_launcher_launch(&self, record: AppsRecentRecord) {
        let mut store = self
            .stores.apps_recent_store
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Err(err) = store.record_launch(record) {
            eprintln!("[shell-app] AppsRecentStore::record_launch failed: {err}");
        }
    }

    /// Opens the standalone "Add Applications" drop-zone & multi-select picker dialog.
    #[allow(dead_code)]
    pub fn open_add_apps_dialog(self: &std::sync::Arc<Self>) {
        self.check_installed_apps_freshness_async();
        let Some(handle) = std::sync::OnceLock::get(&self.windows.add_apps_dialog).cloned() else {
            return;
        };
        let locale = self.locale();
        let dark = self.effective_dark_theme();
        let reduced = self.effective_reduce_transparency();

        let browse_handle = handle.clone();
        let on_browse = std::sync::Arc::new(move || {
            let h = browse_handle.clone();
            let _ = std::thread::Builder::new()
                .name("shell-add-apps-picker".into())
                .spawn(move || {
                    let picked = shell_win32::pick_application_files_multi(0);
                    if !picked.is_empty() {
                        h.update(move |st, _| {
                            st.add_paths(picked);
                        });
                        h.focus();
                    }
                });
        });

        let rt_confirm = std::sync::Arc::clone(self);
        let on_confirm = std::sync::Arc::new(move |paths: Vec<std::path::PathBuf>| {
            if !paths.is_empty() {
                rt_confirm.add_custom_apps_to_launchpad(&paths);
            }
        });

        handle.update(move |st, _| {
            st.reset(locale, dark, reduced);
            st.on_browse = Some(on_browse);
            st.on_confirm = Some(on_confirm);
        });
        if !handle.is_visible() {
            handle.open();
        }
        handle.show();
        handle.focus();
    }

    /// Persists user-selected/dropped application paths into `launchpad_layout.json` and
    /// refreshes Launchpad if open.
    #[allow(dead_code)]
    pub fn add_custom_apps_to_launchpad(&self, paths: &[std::path::PathBuf]) -> usize {
        use shell_win32::dock_store::launchpad_layout::{CustomLauncherApp, FILE_NAME, Layout};
        use std::time::{SystemTime, UNIX_EPOCH};

        let (layout_path, per_page) = {
            let store = self
                .stores.settings_store
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let s = store.settings();
            let per_page =
                (s.launcher_columns.clamp(4, 10) * s.launcher_rows.clamp(3, 8)) as usize;
            (store.path().with_file_name(FILE_NAME), per_page)
        };
        let mut layout = Layout::load(&layout_path).unwrap_or_else(|err| {
            shell_win32::log_warn(format!("Load {FILE_NAME} in add_custom_apps: {err}"));
            Layout::default()
        });
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis().min(u64::MAX as u128) as u64)
            .unwrap_or(0);

        let mut added = 0usize;
        for path in paths {
            if !shell_win32::is_supported_launcher_add_path(path) {
                continue;
            }
            let norm = path.to_string_lossy().trim().to_ascii_lowercase();
            let id = format!("custom:{norm}");
            let title = path
                .file_stem()
                .and_then(|s| s.to_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Application")
                .to_owned();
            let icon_path = shell_win32::resolve_shortcut_target_path(path)
                .or_else(|| Some(path.clone()));
            let app = CustomLauncherApp {
                id,
                title,
                launch_path: path.clone(),
                icon_path,
                added_at_ms: now_ms,
            };
            if layout.add_custom_app(app) {
                added += 1;
            }
        }
        if added > 0 {
            if let Err(err) = layout.save(&layout_path, per_page) {
                shell_win32::log_warn(format!("Save {FILE_NAME} after adding custom apps: {err}"));
            }
            bump_launchpad_layout_cache_epoch();
            self.refresh_apps_launcher();
        }
        added
    }
}
