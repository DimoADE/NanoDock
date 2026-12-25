//! Rune `WindowSpec` host registration, Win32 non-layered transparent window setup, and
//! [`FilesHostHandle`] lifecycle entrypoint for NanoFiles.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, TryLockError, Weak};

use nano_config::{NanoFilesPreferences, NanoWindowOpenBehavior};
use nano_i18n::UiLocale;
use rune::{AnyWindowSpec, App, AppSpec, Tx, WindowGeometry, WindowHandle, WindowSpec};
use shell_win32::folder_handler::FolderOpen;
use shell_win32::{FilesDropEffect, FilesDropEvent, register_files_drop_target};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetWindowLongPtrW, IsIconic, IsWindow, SetWindowLongPtrW, WS_EX_LAYERED,
};

use crate::ui::{
    NANOFILES_COMMAND_BAR_HEIGHT_DIP, NANOFILES_DEFAULT_SIZE, NANOFILES_MIN_SIZE,
    NANOFILES_TAB_BAR_HEIGHT_DIP, NANOFILES_TOOLBAR_HEIGHT_DIP, NanoFilesState, files_view,
    handle_files_key_shortcut,
};

use super::bridge::{FilesHostBridge, extract_win32_hwnd};
use super::controller::FilesWindowController;
use super::instances::{self, Controller};
use super::routing::map_new_file_templates;
#[cfg(any(test, feature = "dev-tooling"))]
use super::scenes::{FILES_SCENES, apply_initial_scene};

/// Options passed to [`build_files_window`] when mounting NanoFiles into a shell or test host.
#[derive(Clone, Copy, Debug, Default)]
pub struct FilesWindowBuildOptions<'a> {
    pub initially_visible: bool,
    pub initial_theme: (bool, bool),
    pub headless: bool,
    pub initial_scene: Option<&'a str>,
}

/// Cloneable host handle controlling the mounted NanoFiles window fleet.
#[derive(Clone)]
pub struct FilesHostHandle {
    primary: Controller,
    bridge: Arc<dyn FilesHostBridge>,
}

impl FilesHostHandle {
    /// Returns the underlying [`FilesHostBridge`].
    #[must_use]
    pub fn bridge(&self) -> &Arc<dyn FilesHostBridge> {
        &self.bridge
    }

    /// Opens or focuses NanoFiles according to user preferences (`PreferExisting` vs new window/tab).
    pub fn open_files(&self, path: Option<PathBuf>) {
        let primary = Arc::downgrade(&self.primary);
        let bridge = Arc::clone(&self.bridge);
        self.bridge.dispatch_on_ui_thread(Box::new(move || {
            let target = instances::preferred(&primary);
            let Some(host) = target.upgrade() else {
                return;
            };
            let Ok(mut ctrl) = host.lock() else {
                return;
            };
            let prefer_existing =
                bridge.nano_window_open_behavior() == NanoWindowOpenBehavior::PreferExisting;
            let live_open =
                ctrl.is_open && ctrl.hwnd != 0 && shell_win32::is_live_window(ctrl.hwnd);
            if live_open && path.is_none() && prefer_existing {
                ctrl.present_window();
            } else if live_open && (path.is_none() || !ctrl.prefs.open_in_new_tab) {
                drop(ctrl);
                instances::spawn_on_ui(&bridge, path);
            } else {
                ctrl.open_window(&target, path);
            }
        }));
    }

    /// Always opens a new NanoFiles window if one is already open, otherwise opens the primary window.
    pub fn open_new_files(&self, path: Option<PathBuf>) {
        let primary = Arc::downgrade(&self.primary);
        let bridge = Arc::clone(&self.bridge);
        self.bridge.dispatch_on_ui_thread(Box::new(move || {
            let target = instances::preferred(&primary);
            let Some(host) = target.upgrade() else {
                return;
            };
            let Ok(mut ctrl) = host.lock() else {
                return;
            };
            if ctrl.is_open {
                drop(ctrl);
                instances::spawn_on_ui(&bridge, path);
            } else {
                ctrl.open_window(&target, path);
            }
        }));
    }

    /// Reveals `select` inside `dir` in NanoFiles asynchronously without blocking the caller.
    pub fn reveal_in_files(&self, dir: PathBuf, select: Option<PathBuf>) {
        let primary = Arc::downgrade(&self.primary);
        let bridge = Arc::clone(&self.bridge);
        self.bridge.dispatch_on_ui_thread(Box::new(move || {
            let target = instances::preferred(&primary);
            let Some(host) = target.upgrade() else {
                return;
            };
            let Ok(mut ctrl) = host.lock() else {
                return;
            };
            if ctrl.is_open && !ctrl.prefs.open_in_new_tab {
                drop(ctrl);
                instances::spawn_on_ui_reveal(&bridge, dir, select);
            } else {
                ctrl.join_active_stage_on_present = true;
                ctrl.reveal_in_window(&target, dir, select);
            }
        }));
    }

    /// Handles a Windows Explorer folder interception handoff (`Win+E` or external folder launch).
    pub fn open_shell_folder(&self, request: FolderOpen) -> bool {
        let external = Arc::downgrade(&self.primary);
        match request {
            FolderOpen::NewWindow => {
                if self.bridge.nano_window_open_behavior() == NanoWindowOpenBehavior::PreferExisting
                {
                    let primary = external.clone();
                    self.bridge.dispatch_on_ui_thread(Box::new(move || {
                        let target = instances::preferred(&primary);
                        let Some(host) = target.upgrade() else {
                            return;
                        };
                        let Ok(mut ctrl) = host.lock() else {
                            return;
                        };
                        ctrl.join_active_stage_on_present = true;
                        let live_open = ctrl.is_open
                            && ctrl.hwnd != 0
                            && shell_win32::is_live_window(ctrl.hwnd);
                        if live_open {
                            ctrl.present_window();
                        } else {
                            ctrl.open_window(&target, None);
                        }
                    }));
                    true
                } else {
                    instances::open_new(&self.bridge)
                }
            }
            FolderOpen::Browse { path, selection } => {
                open_shell_folder(&instances::preferred(&external), path, selection)
            }
        }
    }

    /// Returns `true` if any NanoFiles window (primary or secondary) is currently open.
    #[must_use]
    pub fn is_any_open(&self) -> bool {
        if self.primary.lock().is_ok_and(|ctrl| ctrl.is_open) {
            return true;
        }
        instances::live()
            .into_iter()
            .any(|ctrl| ctrl.lock().is_ok_and(|c| c.is_open))
    }

    /// Closes and hides all open NanoFiles windows cleanly.
    pub fn close_window(&self) {
        instances::close_all();
        let pending = if let Ok(mut ctrl) = self.primary.lock()
            && ctrl.is_open
        {
            ctrl.handle.hide();
            ctrl.on_window_closed();
            ctrl.take_pending_pref_commits()
        } else {
            None
        };
        if let Some((bridge, commits)) = pending {
            FilesWindowController::flush_pending_pref_commits(
                &Arc::downgrade(&self.primary),
                &bridge,
                commits,
            );
        }
    }

    #[cfg(test)]
    pub(crate) fn primary_controller(&self) -> &Controller {
        &self.primary
    }

    fn for_each_controller_reentrant_safe<F>(&self, apply: F)
    where
        F: Fn(&mut FilesWindowController) + Send + Sync + 'static,
    {
        let apply = Arc::new(apply);
        let mut applied_primary = false;
        let mut deferred = Vec::new();
        for arc in instances::live() {
            if Arc::ptr_eq(&arc, &self.primary) {
                applied_primary = true;
            }
            match arc.try_lock() {
                Ok(mut ctrl) => apply(&mut ctrl),
                Err(TryLockError::Poisoned(e)) => apply(&mut e.into_inner()),
                Err(TryLockError::WouldBlock) => deferred.push(Arc::downgrade(&arc)),
            }
        }
        if !applied_primary {
            match self.primary.try_lock() {
                Ok(mut ctrl) => apply(&mut ctrl),
                Err(TryLockError::Poisoned(e)) => apply(&mut e.into_inner()),
                Err(TryLockError::WouldBlock) => deferred.push(Arc::downgrade(&self.primary)),
            }
        }
        if !deferred.is_empty() {
            let bridge = Arc::clone(&self.bridge);
            self.bridge.dispatch_on_ui_thread(Box::new(move || {
                let mut still_locked = Vec::new();
                for weak in deferred {
                    let Some(arc) = weak.upgrade() else {
                        continue;
                    };
                    match arc.try_lock() {
                        Ok(mut ctrl) => apply(&mut ctrl),
                        Err(TryLockError::Poisoned(e)) => apply(&mut e.into_inner()),
                        Err(TryLockError::WouldBlock) => still_locked.push(weak),
                    }
                }
                if !still_locked.is_empty() {
                    bridge.submit_background(Box::new(move || {
                        for weak in still_locked {
                            if let Some(arc) = weak.upgrade() {
                                let mut ctrl = arc.lock().unwrap_or_else(|e| e.into_inner());
                                apply(&mut ctrl);
                            }
                        }
                    }));
                }
            }));
        }
    }

    /// Toggles NanoFiles visibility: closes active windows if open, otherwise opens at `path`.
    pub fn toggle_window(&self, path: Option<PathBuf>) {
        if self.is_any_open() {
            self.close_window();
        } else {
            self.open_files(path);
        }
    }

    /// Pushes updated [`NanoFilesPreferences`] to all live NanoFiles windows and the primary host.
    pub fn apply_preferences(&self, prefs: &NanoFilesPreferences) {
        let prefs = prefs.clone();
        self.for_each_controller_reentrant_safe(move |ctrl| ctrl.apply_preferences(&prefs));
    }

    /// Broadcasts NanoArchive enabled state to all live NanoFiles windows and the primary host.
    pub fn apply_archive_enabled(&self, enabled: bool) {
        self.for_each_controller_reentrant_safe(move |ctrl| ctrl.apply_archive_enabled(enabled));
    }

    /// Synchronizes theme, Reduce Transparency, locale, and sidebar layout across all windows.
    pub fn sync_appearance(
        &self,
        dark: bool,
        reduce_transparency: bool,
        locale: UiLocale,
        tiled_sidebar: bool,
    ) {
        self.for_each_controller_reentrant_safe(move |ctrl| {
            ctrl.sync_appearance(dark, reduce_transparency, locale, tiled_sidebar);
        });
    }

    /// Tears down all NanoFiles controllers, directory watchers, and thumbnail workers.
    pub fn shutdown(&self) {
        self.close_window();
    }
}

fn on_files_window_geometry(state: &mut NanoFilesState, geom: WindowGeometry, tx: &mut Tx) -> bool {
    let scale = if geom.scale_factor.is_finite() && geom.scale_factor > 0.0 {
        geom.scale_factor as f32
    } else {
        1.0
    };
    let w_dip = (geom.physical_size.0 as f32) / scale;
    let h_dip = (geom.physical_size.1 as f32) / scale;
    let top_tabs_h = if state.primary_pane.tabs.len() >= 2 {
        NANOFILES_TAB_BAR_HEIGHT_DIP
    } else {
        0.0
    };
    let header_h = top_tabs_h + NANOFILES_TOOLBAR_HEIGHT_DIP + NANOFILES_COMMAND_BAR_HEIGHT_DIP;
    state.viewport_height = (h_dip - header_h).max(160.0);
    if let Some(arc) = tx.window_key().and_then(instances::find)
        && let Ok(mut ctrl) = arc.lock()
    {
        ctrl.on_window_geometry(w_dip, h_dip, scale);
    }
    false
}

/// Builds the lazy `"files"` Rune [`AnyWindowSpec`] and its [`FilesHostHandle`].
///
/// In live mode (`headless == false`), the window uses `.windowless().release_gpu_when_closed()`
/// and creates **zero** `FilesEngine`, directory watcher, thumbnail worker, or GPU surface until
/// the user explicitly opens NanoFiles.
pub fn build_files_window(
    bridge: Arc<dyn FilesHostBridge>,
    options: FilesWindowBuildOptions<'_>,
) -> (AnyWindowSpec, FilesHostHandle) {
    let (mut app, controller) = build_window(
        Arc::clone(&bridge),
        options.initial_theme,
        options.headless,
        options.initial_scene,
    );
    if !options.headless {
        app = app.windowless().release_gpu_when_closed();
    }
    let win_opts = bridge.window_options(
        NANOFILES_DEFAULT_SIZE,
        NANOFILES_MIN_SIZE,
        options.initially_visible,
        0,
    );
    let spec = WindowSpec::from_app("files", app).options(win_opts).boxed();
    let handle = FilesHostHandle {
        primary: controller,
        bridge,
    };
    (spec, handle)
}

pub(super) fn build_window(
    bridge: Arc<dyn FilesHostBridge>,
    initial_theme: (bool, bool),
    headless: bool,
    initial_scene: Option<&str>,
) -> (App<NanoFilesState>, Controller) {
    let (dark, reduce_transparency) = initial_theme;
    let locale = bridge.locale();
    let prefs = bridge.files_preferences();
    let tiled_sidebar = bridge.tiled_sidebar();

    let spec = build_app_spec();

    let mut initial_state = build_initial_state(
        &bridge,
        &prefs,
        locale,
        dark,
        reduce_transparency,
        tiled_sidebar,
        headless,
        initial_scene,
    );

    if !headless {
        super::sidebar::sync_sidebar(&prefs, &mut initial_state);
    }
    let mut app = bridge.attach_compositor(App::new(spec));
    let handle = app.handle();
    let mut controller = FilesWindowController::new(
        handle.clone(),
        Arc::clone(&bridge),
        prefs,
        locale,
        dark,
        reduce_transparency,
        tiled_sidebar,
        headless,
    );
    controller.drop_bounds = initial_state.drop_bounds.clone();
    let controller = Arc::new(Mutex::new(controller));
    controller
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .self_weak = Arc::downgrade(&controller);

    let source = Arc::downgrade(&controller);
    initial_state.on_window_drop = Some(Arc::new(move |point, paths, move_items| {
        super::windows::drop_at(&source, point, paths, move_items)
    }));
    initial_state.on_build_drag_ghost = Some(Arc::new(move |label, count, is_dir, dark, scale| {
        let bmp = shell_win32::render_compact_drag_ghost_pill(label, count, is_dir, dark, scale)?;
        let img = rune::DragImage::rgba(bmp.width_px, bmp.height_px, &bmp.rgba)?;
        Some(
            img.size(bmp.width_dip, bmp.height_dip)
                .hotspot(bmp.hotspot_dip.0, bmp.hotspot_dip.1),
        )
    }));
    let ctrl_act = Arc::downgrade(&controller);
    let handle_act = handle.clone();
    initial_state.on_action = Some(Arc::new(move |action| {
        let weak_ui = Weak::clone(&ctrl_act);
        handle_act.update(move |state, _| {
            if let Some(arc) = weak_ui.upgrade() {
                FilesWindowController::dispatch_action_and_flush(&arc, action, state);
            }
        });
    }));

    app = app
        .init(move || initial_state)
        .on_modifiers(|state, mods, _| state.option_alt_held = mods.shift)
        .on_key_capture(handle_files_key_shortcut)
        .on_window_geometry(on_files_window_geometry);

    if !headless {
        let ctrl_open = Arc::clone(&controller);
        let ctrl_rel = Arc::clone(&controller);
        let handle_reg = handle.clone();
        app = app
            .on_focus(|state, focused, tx| {
                state.window_active = focused;
                if focused && let Some(key) = tx.window_key() {
                    instances::focus(key);
                    if let Some(arc) = instances::find(key)
                        && let Ok(mut ctrl) = arc.try_lock()
                    {
                        ctrl.refresh_cut_state_from_clipboard(state);
                        ctrl.refresh_on_window_focus(state, &Arc::downgrade(&arc));
                    }
                }
            })
            .on_window(move |wh| {
                instances::register(wh.key(), &ctrl_open, handle_reg.clone());
                if let Some(hwnd) = extract_win32_hwnd(wh)
                    && let Ok(mut ctrl) = ctrl_open.lock()
                {
                    ctrl.attach_hwnd(wh, hwnd, &ctrl_open);
                }
            })
            .on_window_released(move |wh| {
                instances::unregister(wh.key());
                let pending = if let Ok(mut ctrl) = ctrl_rel.lock() {
                    ctrl.on_window_released();
                    ctrl.take_pending_pref_commits()
                } else {
                    None
                };
                if let Some((bridge, commits)) = pending {
                    FilesWindowController::flush_pending_pref_commits(
                        &Arc::downgrade(&ctrl_rel),
                        &bridge,
                        commits,
                    );
                }
            });
    }

    (app, controller)
}

#[cfg(any(test, feature = "dev-tooling"))]
fn build_app_spec() -> AppSpec<NanoFilesState> {
    AppSpec {
        scenes: FILES_SCENES,
        ..AppSpec::new(
            "NanoFiles",
            NANOFILES_DEFAULT_SIZE,
            NanoFilesState::default,
            files_view,
        )
    }
}

#[cfg(not(any(test, feature = "dev-tooling")))]
fn build_app_spec() -> AppSpec<NanoFilesState> {
    AppSpec::new(
        "NanoFiles",
        NANOFILES_DEFAULT_SIZE,
        NanoFilesState::default,
        files_view,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_initial_state(
    bridge: &Arc<dyn FilesHostBridge>,
    prefs: &NanoFilesPreferences,
    locale: UiLocale,
    dark: bool,
    reduce_transparency: bool,
    tiled_sidebar: bool,
    headless: bool,
    initial_scene: Option<&str>,
) -> NanoFilesState {
    #[cfg(any(test, feature = "dev-tooling"))]
    if headless {
        let mut st = NanoFilesState::sample_state(dark, reduce_transparency, false);
        if let Some(scene) = initial_scene {
            apply_initial_scene(&mut st, scene);
        }
        return st;
    }
    let _ = (headless, initial_scene);
    NanoFilesState {
        locale,
        dark,
        reduce_transparency,
        tiled_sidebar,
        show_drop_shelf: prefs.show_drop_shelf,
        archive_enabled: bridge.archive_enabled(),
        show_path_bar: prefs.show_path_bar,
        new_file_templates: map_new_file_templates(&prefs.new_file_templates),
        compact_rows: prefs.compact_rows,
        folders_first: prefs.folders_first,
        ..NanoFilesState::default()
    }
}

pub(super) fn open_shell_folder(
    external: &Weak<Mutex<FilesWindowController>>,
    path: PathBuf,
    selection: Vec<PathBuf>,
) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
    let Some(arc) = external.upgrade() else {
        return false;
    };
    let (reply, result) = std::sync::mpsc::sync_channel(1);
    let handle = {
        let Ok(mut ctrl) = arc.lock() else {
            return false;
        };
        if std::time::Instant::now() >= deadline {
            return false;
        }
        let request = super::workspace::PendingOpen {
            generation: 0,
            location: shell_files::BrowseLocation::Local(path),
            deadline,
            selection,
            reply,
        };
        ctrl.prepare_shell_folder(external, request);
        ctrl.handle.clone()
    };
    let remaining = deadline.saturating_duration_since(std::time::Instant::now());
    let acknowledgement = result.recv_timeout(remaining);
    if let Ok(false) = acknowledgement {
        return false;
    }
    if acknowledgement.is_err() {
        let mut rejected = false;
        let pending = {
            let Ok(mut ctrl) = arc.lock() else {
                return false;
            };
            if ctrl
                .pending_open
                .as_ref()
                .is_some_and(|r| r.deadline == deadline)
            {
                ctrl.reject_shell_folder();
                rejected = true;
                ctrl.take_pending_pref_commits()
            } else if ctrl.last_shell_open != Some(deadline) || !ctrl.is_open {
                return false;
            } else {
                None
            }
        };
        if let Some((bridge, commits)) = pending {
            FilesWindowController::flush_pending_pref_commits(external, &bridge, commits);
        }
        if rejected {
            return false;
        }
    }
    let show_deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        let live_hwnd = arc.lock().ok().map_or(0, |ctrl| ctrl.hwnd);
        let is_iconic = live_hwnd != 0
            && unsafe {
                let h = HWND(live_hwnd as *mut _);
                IsWindow(Some(h)).as_bool() && IsIconic(h).as_bool()
            };
        if handle.is_visible() && !is_iconic {
            if live_hwnd != 0 {
                let _ = shell_win32::restore_window_preserve_others(live_hwnd);
            }
            break;
        }
        if handle.window_error().is_some() || std::time::Instant::now() >= show_deadline {
            shell_win32::log_warn("[NanoFiles] Folder view did not become visible");
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    true
}

/// Keep NanoFiles on Rune's non-layered DirectComposition surface.
pub(super) fn prepare_files_hwnd(bridge: &dyn FilesHostBridge, hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    bridge.prepare_window(hwnd);
    let hwnd_win = HWND(hwnd as *mut _);
    // SAFETY: `IsWindow` validates `hwnd_win` before modifying extended styles.
    unsafe {
        if !IsWindow(Some(hwnd_win)).as_bool() {
            return;
        }
        let ex_style = GetWindowLongPtrW(hwnd_win, GWL_EXSTYLE) as u32;
        if (ex_style & WS_EX_LAYERED.0) != 0 {
            let cleaned = ex_style & !WS_EX_LAYERED.0;
            SetWindowLongPtrW(hwnd_win, GWL_EXSTYLE, cleaned as isize);
        }
    }
}

impl FilesWindowController {
    /// Attaches Win32 styling and OLE `IDropTarget` to the live HWND.
    pub(super) fn attach_hwnd(
        &mut self,
        handle: &WindowHandle,
        hwnd: isize,
        self_arc: &Arc<Mutex<Self>>,
    ) {
        self.window_handle = Some(handle.clone());
        let prev_hwnd = self.hwnd;
        self.hwnd = hwnd;
        if prev_hwnd != 0 && prev_hwnd != hwnd {
            shell_win32::unregister_own_app_window(prev_hwnd);
            self.bridge.notify_own_app_closed(prev_hwnd);
        }
        shell_win32::register_own_app_window(
            hwnd,
            shell_win32::OwnAppWindowSpec::new(shell_win32::OWN_APP_ID_FILES, "NanoFiles"),
        );
        prepare_files_hwnd(self.bridge.as_ref(), hwnd);
        let join_stage = std::mem::take(&mut self.join_active_stage_on_present);
        self.bridge.request_tracker_refresh(false);
        if join_stage {
            self.bridge.notify_own_app_join_active_stage(hwnd);
        } else {
            self.bridge.notify_own_app_shown(hwnd);
        }

        if prev_hwnd == hwnd && self.drop_target.is_some() {
            return;
        }
        self.drop_target = None;
        let weak_drop = Arc::downgrade(self_arc);
        match register_files_drop_target(
            hwnd,
            Arc::new(move |ev: FilesDropEvent| {
                let Some(arc) = weak_drop.upgrade() else {
                    return FilesDropEffect::None;
                };
                let Ok(mut ctrl) = arc.lock() else {
                    return FilesDropEffect::None;
                };
                ctrl.handle_ole_drop_event(ev)
            }),
        ) {
            Ok(guard) => self.drop_target = Some(guard),
            Err(err) => eprintln!("[feat-files] NanoFiles register_files_drop_target failed: {err}"),
        }
    }

    pub(super) fn on_window_geometry(&mut self, width_dip: f32, height_dip: f32, scale: f32) {
        self.window_size_dip = (width_dip.max(1.0), height_dip.max(1.0));
        if scale.is_finite() && scale > 0.0 {
            self.window_scale = scale;
        }
    }

    /// LIFO teardown invoked by Rune's `on_window_released` right before HWND/GPU destruction.
    pub(super) fn on_window_released(&mut self) {
        let old_hwnd = self.hwnd;
        self.drop_target = None;
        self.window_handle = None;
        self.hwnd = 0;
        if old_hwnd != 0 {
            shell_win32::unregister_own_app_window(old_hwnd);
            self.bridge.request_tracker_refresh(false);
            self.bridge.notify_own_app_closed(old_hwnd);
        }
        self.on_window_closed();
    }
}
