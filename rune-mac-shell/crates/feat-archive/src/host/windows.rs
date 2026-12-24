//! Rune `WindowSpec` host registration for `"archive"`, `"archive_wizard"`, and `"archive_hud"`,
//! OLE drop target wiring, non-layered DirectComposition setup, and owned [`ArchiveIpcServer`]
//! lifecycle via [`ArchiveHostHandle`].

use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};

use nano_config::NanoArchivePreferences;
use nano_i18n::UiLocale;
use rune::{AnyWindowSpec, App, AppSpec, WindowSpec};
use shell_archive::ExtractMode;
use shell_compositor::{BackdropStyle, HostBackdropController};
use shell_win32::{FilesDropEffect, FilesDropEvent, register_files_drop_target};

use crate::ui::{
    ARCHIVE_BOTTOM_BAR_HEIGHT_DIP, ARCHIVE_TITLEBAR_HEIGHT_DIP, ARCHIVE_TOOLBAR_HEIGHT_DIP,
    ArchiveAction, ArchiveWindowMode, CompressWizardWindowState, NANOARCHIVE_DEFAULT_SIZE,
    NANOARCHIVE_HUD_SIZE, NANOARCHIVE_MIN_SIZE, NANOARCHIVE_WIZARD_MIN_SIZE,
    NANOARCHIVE_WIZARD_SIZE, NanoArchiveState, ProgressHudState, archive_view,
    compress_wizard_window_view, handle_archive_key_shortcut, progress_hud_view,
};

use super::actions::{
    handle_archive_action, handle_window_control, handle_wizard_action,
    handle_wizard_window_control,
};
use super::bridge::ArchiveHostBridge;
use super::controller::{ArchiveHostCommand, ArchiveWindowController, host_cmd_from_ipc};
use super::ipc::ArchiveIpcServer;
use super::window_util::{
    extract_win32_hwnd, hud_window_options, prepare_archive_hwnd, standalone_window_options,
    strip_layered_style,
};

/// Build options for creating the NanoArchive Rune window trio.
#[derive(Clone, Copy, Debug, Default)]
pub struct ArchiveWindowBuildOptions<'a> {
    pub archive_visible: bool,
    pub wizard_visible: bool,
    pub hud_visible: bool,
    pub headless: bool,
    pub initial_scene: Option<&'a str>,
}

/// Thread-safe handle to a mounted NanoArchive host controller and its owned [`ArchiveIpcServer`].
///
/// Owns `Mutex<Option<ArchiveIpcServer>>` directly so the host shell never needs a type-erased
/// `dyn Any` IPC slot; calling [`Self::shutdown`] cleanly stops the IPC server and releases all
/// temp-edit watchers and Win32 handles.
#[derive(Clone)]
pub struct ArchiveHostHandle {
    controller: Arc<Mutex<ArchiveWindowController>>,
    ipc_server: Arc<Mutex<Option<ArchiveIpcServer>>>,
    headless: bool,
}

impl ArchiveHostHandle {
    /// Wraps a constructed [`ArchiveWindowController`] with an empty IPC server slot.
    pub(crate) fn from_controller(
        controller: Arc<Mutex<ArchiveWindowController>>,
        headless: bool,
    ) -> Self {
        Self {
            controller,
            ipc_server: Arc::new(Mutex::new(None)),
            headless,
        }
    }

    /// Returns `true` when constructed in headless verification mode.
    #[must_use]
    pub const fn is_headless(&self) -> bool {
        self.headless
    }

    /// Returns `true` while a live single-instance [`ArchiveIpcServer`] is active.
    #[must_use]
    pub fn has_live_ipc_server(&self) -> bool {
        self.ipc_server
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    /// Starts the live single-instance NanoArchive IPC receiver (`HWND_MESSAGE` + `WM_COPYDATA`)
    /// if not headless and not already running.
    pub fn start_live_ipc_server(&self) -> Result<(), String> {
        if self.headless {
            return Ok(());
        }
        let mut slot = self.ipc_server.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_some() {
            return Ok(());
        }
        let weak_ctrl = Arc::downgrade(&self.controller);
        let server = ArchiveIpcServer::start(Arc::new(move |ipc_cmd| {
            if let Some(arc) = weak_ctrl.upgrade()
                && let Ok(mut ctrl) = arc.lock()
            {
                ctrl.dispatch_host_command(host_cmd_from_ipc(ipc_cmd), &weak_ctrl);
            }
        }))?;
        *slot = Some(server);
        Ok(())
    }

    /// Stops and drops the live single-instance IPC server if running.
    pub fn stop_live_ipc_server(&self) {
        if let Ok(mut slot) = self.ipc_server.lock() {
            slot.take();
        }
    }

    /// Opens the NanoArchive Hub workspace window.
    pub fn open_hub(&self) {
        if let Ok(mut ctrl) = self.controller.lock() {
            ctrl.open_hub();
        }
    }

    /// Opens `path` inside the NanoArchive Explorer window.
    pub fn open_archive(&self, path: PathBuf) {
        if let Ok(mut ctrl) = self.controller.lock() {
            ctrl.open_archive(path, None);
        }
    }

    /// Closes/hides the primary NanoArchive window and releases cached indices.
    pub fn close_archive_window(&self) {
        if let Ok(mut ctrl) = self.controller.lock() {
            ctrl.close_archive_window();
        }
    }

    /// Opens `path` in Explorer view with the right-side Smart Extract drawer expanded.
    pub fn open_archive_smart_extract(&self, path: PathBuf) {
        if let Ok(mut ctrl) = self.controller.lock() {
            ctrl.open_archive_smart_extract(path);
        }
    }

    /// Opens the standalone New Archive Wizard prefilled with `sources`.
    pub fn open_compress_wizard(&self, sources: Vec<PathBuf>) {
        if let Ok(mut ctrl) = self.controller.lock() {
            ctrl.open_compress_wizard(sources);
        }
    }

    /// Starts an extraction task with the compact Silent Operation HUD.
    pub fn start_extract(&self, archive: PathBuf, mode: ExtractMode, dest: Option<PathBuf>) {
        if let Ok(mut ctrl) = self.controller.lock() {
            ctrl.start_extract(archive, mode, dest, None, true);
        }
    }

    /// Starts a one-click quick compress task (`ZIP` or `7z`) with the Silent Operation HUD.
    pub fn start_quick_compress(&self, sources: Vec<PathBuf>, use_7z: bool) {
        if let Ok(mut ctrl) = self.controller.lock() {
            ctrl.start_quick_compress(sources, use_7z);
        }
    }

    /// Starts an archive integrity verification task and displays the Test Report dialog.
    pub fn start_test(&self, archive: PathBuf) {
        let weak = Arc::downgrade(&self.controller);
        if let Ok(mut ctrl) = self.controller.lock() {
            ctrl.start_test_archive(archive, &weak);
        }
    }

    /// Dispatches a high-level [`ArchiveHostCommand`] onto the controller.
    pub fn dispatch_host_command(&self, cmd: ArchiveHostCommand) {
        let weak = Arc::downgrade(&self.controller);
        if let Ok(mut ctrl) = self.controller.lock() {
            ctrl.dispatch_host_command(cmd, &weak);
        }
    }

    /// Applies updated persisted [`NanoArchivePreferences`].
    pub fn apply_preferences(&self, prefs: &NanoArchivePreferences) {
        if let Ok(mut ctrl) = self.controller.lock() {
            ctrl.apply_preferences(prefs);
        }
    }

    /// Synchronizes theme, Reduce Transparency, locale, and sidebar presentation.
    pub fn sync_appearance(
        &self,
        dark: bool,
        reduce_transparency: bool,
        locale: UiLocale,
        tiled_sidebar: bool,
    ) {
        if let Ok(mut ctrl) = self.controller.lock() {
            ctrl.sync_appearance(dark, reduce_transparency, locale, tiled_sidebar);
        }
    }

    /// Stops the owned IPC server and tears down temp-edit watchers, drop targets, and backdrops.
    pub fn shutdown(&self) {
        self.stop_live_ipc_server();
        if let Ok(mut ctrl) = self.controller.lock() {
            ctrl.shutdown();
        }
    }
}

/// Builds the lazy `"archive"`, `"archive_wizard"`, and `"archive_hud"` Rune `AnyWindowSpec`
/// trio and returns their [`ArchiveHostHandle`].
pub fn build_archive_windows(
    bridge: Arc<dyn ArchiveHostBridge>,
    opts: ArchiveWindowBuildOptions<'_>,
) -> ([AnyWindowSpec; 3], ArchiveHostHandle) {
    let prefs = bridge.archive_preferences();
    let locale = bridge.locale();
    let dark = bridge.effective_dark_theme();
    let reduce_tp = bridge.effective_reduce_transparency();
    let tiled = bridge.tiled_sidebar();
    let metrics = bridge.display_metrics();

    let (archive_app, wizard_app, hud_app, controller) = build_apps_and_controller(
        Some(Arc::clone(&bridge)),
        prefs,
        locale,
        dark,
        reduce_tp,
        tiled,
        opts.headless,
        false,
        opts.initial_scene,
    );
    let handle = ArchiveHostHandle::from_controller(controller, opts.headless);

    let archive_spec = WindowSpec::from_app("archive", archive_app)
        .options(standalone_window_options(
            metrics,
            NANOARCHIVE_DEFAULT_SIZE,
            NANOARCHIVE_MIN_SIZE,
            opts.archive_visible,
            opts.headless,
        ))
        .boxed();
    let wizard_spec = WindowSpec::from_app("archive_wizard", wizard_app)
        .options(standalone_window_options(
            metrics,
            NANOARCHIVE_WIZARD_SIZE,
            NANOARCHIVE_WIZARD_MIN_SIZE,
            opts.wizard_visible,
            opts.headless,
        ))
        .boxed();
    let hud_spec = WindowSpec::from_app("archive_hud", hud_app)
        .options(hud_window_options(metrics, opts.hud_visible, opts.headless))
        .boxed();
    ([archive_spec, wizard_spec, hud_spec], handle)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_apps_and_controller(
    bridge: Option<Arc<dyn ArchiveHostBridge>>,
    prefs: NanoArchivePreferences,
    locale: UiLocale,
    dark: bool,
    reduce_transparency: bool,
    tiled_sidebar: bool,
    headless: bool,
    is_standalone: bool,
    initial_scene: Option<&str>,
) -> (
    App<NanoArchiveState>,
    App<CompressWizardWindowState>,
    App<ProgressHudState>,
    Arc<Mutex<ArchiveWindowController>>,
) {
    let (archive_spec, wizard_spec, hud_spec) = build_app_specs();
    let mut archive_app = App::new(archive_spec);
    let mut wizard_app = App::new(wizard_spec);
    let mut hud_app = App::new(hud_spec);
    if let Some(ref b) = bridge {
        archive_app = b.attach_archive_compositor(archive_app);
        wizard_app = b.attach_wizard_compositor(wizard_app);
        hud_app = b.attach_hud_compositor(hud_app);
    }

    let archive_handle = archive_app.handle();
    let wizard_handle = wizard_app.handle();
    let hud_handle = hud_app.handle();

    let controller = Arc::new(Mutex::new(ArchiveWindowController::new(
        archive_handle.clone(),
        wizard_handle.clone(),
        hud_handle.clone(),
        bridge,
        prefs.clone(),
        locale,
        dark,
        reduce_transparency,
        tiled_sidebar,
        headless,
        is_standalone,
    )));
    ArchiveWindowController::bind_queue_observer(&controller);

    let (mut initial_archive, mut initial_wizard, mut initial_hud) = build_initial_states(
        &prefs,
        locale,
        dark,
        reduce_transparency,
        tiled_sidebar,
        headless,
        initial_scene,
    );

    wire_app_callbacks(
        &controller,
        &archive_handle,
        &wizard_handle,
        &mut initial_archive,
        &mut initial_wizard,
        &mut initial_hud,
    );

    archive_app = archive_app
        .init(move || initial_archive)
        .on_key_capture(|state, ev, tx| {
            if ev.key != rune::Key::Escape && tx.text_focused() {
                return false;
            }
            let handled = handle_archive_key_shortcut(state, &ev.key, ev.mods);
            if state.search_focus_requested {
                state.search_focus_requested = false;
                tx.focus("archive-toolbar-search-input", true);
            }
            handled
        })
        .on_window_geometry(|state, geom, _| {
            let scale = if geom.scale_factor.is_finite() && geom.scale_factor > 0.0 {
                geom.scale_factor as f32
            } else {
                1.0
            };
            let h_dip = (geom.physical_size.1 as f32) / scale;
            let chrome = ARCHIVE_TITLEBAR_HEIGHT_DIP
                + ARCHIVE_BOTTOM_BAR_HEIGHT_DIP
                + if state.mode == ArchiveWindowMode::Explorer {
                    ARCHIVE_TOOLBAR_HEIGHT_DIP
                } else {
                    0.0
                };
            let next_h = (h_dip - chrome).max(160.0);
            let changed = (state.viewport_height - next_h).abs() > 0.5;
            state.viewport_height = next_h;
            changed
        });

    wizard_app = wizard_app.init(move || initial_wizard);
    hud_app = hud_app.init(move || initial_hud);

    if !headless {
        let bridge_for_lifecycle = controller
            .lock()
            .ok()
            .and_then(|c| c.bridge.clone());
        archive_app =
            attach_live_archive_lifecycle(archive_app, &controller, bridge_for_lifecycle.clone());
        wizard_app = attach_live_wizard_lifecycle(wizard_app, &controller, bridge_for_lifecycle);
        hud_app = attach_live_hud_lifecycle(hud_app, &controller);
    }

    (archive_app, wizard_app, hud_app, controller)
}

#[cfg(any(test, feature = "dev-tooling"))]
fn build_app_specs() -> (
    AppSpec<NanoArchiveState>,
    AppSpec<CompressWizardWindowState>,
    AppSpec<ProgressHudState>,
) {
    use super::scenes::{ARCHIVE_SCENES, HUD_SCENES, WIZARD_SCENES};
    (
        AppSpec {
            scenes: ARCHIVE_SCENES,
            ..AppSpec::new(
                "NanoArchive",
                NANOARCHIVE_DEFAULT_SIZE,
                NanoArchiveState::default,
                archive_view,
            )
        },
        AppSpec {
            scenes: WIZARD_SCENES,
            ..AppSpec::new(
                "NanoArchive Compress",
                NANOARCHIVE_WIZARD_SIZE,
                CompressWizardWindowState::default,
                compress_wizard_window_view,
            )
        },
        AppSpec {
            scenes: HUD_SCENES,
            ..AppSpec::new(
                "NanoArchive HUD",
                NANOARCHIVE_HUD_SIZE,
                ProgressHudState::default,
                progress_hud_view,
            )
        },
    )
}

#[cfg(not(any(test, feature = "dev-tooling")))]
fn build_app_specs() -> (
    AppSpec<NanoArchiveState>,
    AppSpec<CompressWizardWindowState>,
    AppSpec<ProgressHudState>,
) {
    (
        AppSpec::new(
            "NanoArchive",
            NANOARCHIVE_DEFAULT_SIZE,
            NanoArchiveState::default,
            archive_view,
        ),
        AppSpec::new(
            "NanoArchive Compress",
            NANOARCHIVE_WIZARD_SIZE,
            CompressWizardWindowState::default,
            compress_wizard_window_view,
        ),
        AppSpec::new(
            "NanoArchive HUD",
            NANOARCHIVE_HUD_SIZE,
            ProgressHudState::default,
            progress_hud_view,
        ),
    )
}

#[cfg(any(test, feature = "dev-tooling"))]
fn build_initial_states(
    prefs: &NanoArchivePreferences,
    locale: UiLocale,
    dark: bool,
    reduce_transparency: bool,
    tiled_sidebar: bool,
    headless: bool,
    initial_scene: Option<&str>,
) -> (
    NanoArchiveState,
    CompressWizardWindowState,
    ProgressHudState,
) {
    use super::scenes::{
        apply_initial_archive_scene, apply_initial_hud_scene, apply_initial_wizard_scene,
    };

    if headless {
        let mut archive = crate::ui::sample_explorer_state(dark, reduce_transparency);
        let mut wizard = crate::ui::sample_wizard_window_state(dark, reduce_transparency, false);
        let mut hud = crate::ui::sample_hud_state(dark, reduce_transparency);
        if let Some(scene) = initial_scene {
            apply_initial_archive_scene(&mut archive, scene);
            apply_initial_wizard_scene(&mut wizard, scene);
            apply_initial_hud_scene(&mut hud, scene);
        }
        return (archive, wizard, hud);
    }

    build_live_initial_states(prefs, locale, dark, reduce_transparency, tiled_sidebar)
}

#[cfg(not(any(test, feature = "dev-tooling")))]
fn build_initial_states(
    prefs: &NanoArchivePreferences,
    locale: UiLocale,
    dark: bool,
    reduce_transparency: bool,
    tiled_sidebar: bool,
    _headless: bool,
    _initial_scene: Option<&str>,
) -> (
    NanoArchiveState,
    CompressWizardWindowState,
    ProgressHudState,
) {
    build_live_initial_states(prefs, locale, dark, reduce_transparency, tiled_sidebar)
}

fn build_live_initial_states(
    prefs: &NanoArchivePreferences,
    locale: UiLocale,
    dark: bool,
    reduce_transparency: bool,
    tiled_sidebar: bool,
) -> (
    NanoArchiveState,
    CompressWizardWindowState,
    ProgressHudState,
) {
    (
        NanoArchiveState {
            locale,
            dark,
            reduce_transparency,
            tiled_sidebar,
            sidebar_visible: prefs.show_tree_sidebar,
            queue_parallel: prefs.max_parallel_tasks > 1,
            ..Default::default()
        },
        CompressWizardWindowState {
            locale,
            dark,
            reduce_transparency,
            ..Default::default()
        },
        ProgressHudState {
            locale,
            dark,
            reduce_transparency,
            ..Default::default()
        },
    )
}

fn wire_app_callbacks(
    controller: &Arc<Mutex<ArchiveWindowController>>,
    archive_handle: &rune::AppHandle<NanoArchiveState>,
    wizard_handle: &rune::AppHandle<CompressWizardWindowState>,
    initial_archive: &mut NanoArchiveState,
    initial_wizard: &mut CompressWizardWindowState,
    initial_hud: &mut ProgressHudState,
) {
    let ctrl_act = Arc::downgrade(controller);
    let handle_act = archive_handle.clone();
    initial_archive.on_action = Some(Arc::new(move |action| {
        let weak = Weak::clone(&ctrl_act);
        handle_act.update(move |state, _| {
            if let Some(arc) = weak.upgrade()
                && let Ok(mut ctrl) = arc.lock()
            {
                handle_archive_action(&mut ctrl, action, Some(state), &weak);
            }
        });
    }));

    let ctrl_win = Arc::downgrade(controller);
    initial_archive.on_window_control = Some(Arc::new(move |control| {
        if let Some(arc) = ctrl_win.upgrade()
            && let Ok(mut ctrl) = arc.lock()
        {
            handle_window_control(&mut ctrl, control);
        }
    }));

    let ctrl_wiz_act = Arc::downgrade(controller);
    let handle_wiz = wizard_handle.clone();
    initial_wizard.on_action = Some(Arc::new(move |action| {
        let weak = Weak::clone(&ctrl_wiz_act);
        handle_wiz.update(move |state, _| {
            if let Some(arc) = weak.upgrade()
                && let Ok(mut ctrl) = arc.lock()
            {
                handle_wizard_action(&mut ctrl, action, state, &weak);
            }
        });
    }));

    let ctrl_wiz_win = Arc::downgrade(controller);
    initial_wizard.on_window_control = Some(Arc::new(move |control| {
        if let Some(arc) = ctrl_wiz_win.upgrade()
            && let Ok(mut ctrl) = arc.lock()
        {
            handle_wizard_window_control(&mut ctrl, control);
        }
    }));

    let ctrl_hud_act = Arc::downgrade(controller);
    initial_hud.on_action = Some(Arc::new(move |action| {
        if let Some(arc) = ctrl_hud_act.upgrade()
            && let Ok(mut ctrl) = arc.lock()
        {
            handle_archive_action(&mut ctrl, action, None, &ctrl_hud_act);
        }
    }));
}

fn attach_live_archive_lifecycle(
    app: App<NanoArchiveState>,
    controller: &Arc<Mutex<ArchiveWindowController>>,
    bridge: Option<Arc<dyn ArchiveHostBridge>>,
) -> App<NanoArchiveState> {
    let ctrl_open = Arc::clone(controller);
    let ctrl_rel = Arc::clone(controller);
    app.windowless()
        .release_gpu_when_closed()
        .on_focus(|state, focused, _| state.window_active = focused)
        .on_window(move |wh| {
            if let Some(hwnd) = extract_win32_hwnd(wh) {
                let host_prepared = bridge
                    .as_ref()
                    .is_some_and(|b| b.prepare_standalone_window(hwnd));
                prepare_archive_hwnd(hwnd, host_prepared);
                if let Ok(mut ctrl) = ctrl_open.lock() {
                    let prev = ctrl.archive_hwnd;
                    ctrl.archive_hwnd = hwnd;
                    ctrl.archive_open = true;
                    if prev != 0 && prev != hwnd {
                        shell_win32::unregister_own_app_window(prev);
                        if let Some(b) = &ctrl.bridge {
                            b.notify_own_app_closed(prev);
                        }
                    }
                    shell_win32::register_own_app_window(
                        hwnd,
                        shell_win32::OwnAppWindowSpec::new(
                            shell_win32::OWN_APP_ID_ARCHIVE,
                            "NanoArchive",
                        ),
                    );
                    if let Some(b) = &ctrl.bridge {
                        b.request_tracker_refresh(false);
                        b.notify_own_app_shown(hwnd);
                    }
                    ctrl.drop_target = install_drop_target(hwnd, &ctrl_open);
                    ctrl.refresh_vault_and_assoc();
                }
            }
        })
        .on_window_released(move |_wh| {
            if let Ok(mut ctrl) = ctrl_rel.lock() {
                let old = ctrl.archive_hwnd;
                ctrl.archive_hwnd = 0;
                ctrl.archive_open = false;
                ctrl.drop_target = None;
                ctrl.clear_window_ui_state();
                if old != 0 {
                    shell_win32::unregister_own_app_window(old);
                    if let Some(b) = &ctrl.bridge {
                        b.request_tracker_refresh(false);
                        b.notify_own_app_closed(old);
                    }
                }
                ctrl.maybe_quit_standalone();
            }
        })
}

fn attach_live_wizard_lifecycle(
    app: App<CompressWizardWindowState>,
    controller: &Arc<Mutex<ArchiveWindowController>>,
    bridge: Option<Arc<dyn ArchiveHostBridge>>,
) -> App<CompressWizardWindowState> {
    let ctrl_open = Arc::clone(controller);
    let ctrl_rel = Arc::clone(controller);
    app.windowless()
        .release_gpu_when_closed()
        .on_focus(|state, focused, _| state.window_active = focused)
        .on_window(move |wh| {
            if let Some(hwnd) = extract_win32_hwnd(wh) {
                let host_prepared = bridge
                    .as_ref()
                    .is_some_and(|b| b.prepare_standalone_window(hwnd));
                prepare_archive_hwnd(hwnd, host_prepared);
                if let Ok(mut ctrl) = ctrl_open.lock() {
                    let prev = ctrl.wizard_hwnd;
                    ctrl.wizard_hwnd = hwnd;
                    ctrl.wizard_window_handle = Some(wh.clone());
                    ctrl.wizard_open = true;
                    if prev != 0 && prev != hwnd {
                        shell_win32::unregister_own_app_window(prev);
                        if let Some(b) = &ctrl.bridge {
                            b.notify_own_app_closed(prev);
                        }
                    }
                    shell_win32::register_own_app_window(
                        hwnd,
                        shell_win32::OwnAppWindowSpec::new(
                            shell_win32::OWN_APP_ID_ARCHIVE,
                            "NanoArchive",
                        ),
                    );
                    if let Some(b) = &ctrl.bridge {
                        b.request_tracker_refresh(false);
                        b.notify_own_app_shown(hwnd);
                    }
                    ctrl.wizard_drop_target = install_wizard_drop_target(hwnd, &ctrl_open);
                }
            }
        })
        .on_window_released(move |_wh| {
            if let Ok(mut ctrl) = ctrl_rel.lock() {
                let old = ctrl.wizard_hwnd;
                ctrl.wizard_hwnd = 0;
                ctrl.wizard_window_handle = None;
                ctrl.wizard_open = false;
                ctrl.wizard_drop_target = None;
                ctrl.wizard_handle.update_if(|st, _| {
                    st.wizard.source_paths = Vec::new();
                    st.wizard.preview_items = Vec::new();
                    st.wizard.source_total_bytes = 0;
                    false
                });
                if old != 0 {
                    shell_win32::unregister_own_app_window(old);
                    if let Some(b) = &ctrl.bridge {
                        b.request_tracker_refresh(false);
                        b.notify_own_app_closed(old);
                    }
                }
                ctrl.maybe_quit_standalone();
            }
        })
}

fn attach_live_hud_lifecycle(
    app: App<ProgressHudState>,
    controller: &Arc<Mutex<ArchiveWindowController>>,
) -> App<ProgressHudState> {
    let ctrl_open = Arc::clone(controller);
    let ctrl_rel = Arc::clone(controller);
    app.windowless()
        .release_gpu_when_closed()
        .on_focus(|state, focused, _| state.window_active = focused)
        .on_window(move |wh| {
            if let Some(hwnd) = extract_win32_hwnd(wh) {
                strip_layered_style(hwnd);
                if let Ok(mut ctrl) = ctrl_open.lock() {
                    ctrl.hud_hwnd = hwnd;
                    ctrl.hud_open = true;
                    if let Some(bridge) = &ctrl.bridge {
                        bridge.register_own_hwnd(hwnd);
                    }
                    if let Ok(backdrop) =
                        HostBackdropController::attach_with_style(hwnd, BackdropStyle::popover())
                    {
                        ctrl.hud_backdrop = Some(backdrop);
                        ctrl.sync_hud_backdrop();
                    }
                }
            }
        })
        .on_window_released(move |_wh| {
            if let Ok(mut ctrl) = ctrl_rel.lock() {
                let old = ctrl.hud_hwnd;
                ctrl.hud_backdrop = None;
                ctrl.hud_hwnd = 0;
                ctrl.hud_open = false;
                if old != 0
                    && let Some(bridge) = &ctrl.bridge
                {
                    bridge.unregister_own_hwnd(old);
                }
                ctrl.maybe_quit_standalone();
            }
        })
}

fn install_wizard_drop_target(
    hwnd: isize,
    controller: &Arc<Mutex<ArchiveWindowController>>,
) -> Option<shell_win32::OleDropTargetGuard> {
    let weak = Arc::downgrade(controller);
    register_files_drop_target(
        hwnd,
        Arc::new(move |ev: FilesDropEvent| {
            let Some(arc) = weak.upgrade() else {
                return FilesDropEffect::None;
            };
            let Ok(mut ctrl) = arc.lock() else {
                return FilesDropEffect::None;
            };
            match ev {
                FilesDropEvent::DragEnter { .. } | FilesDropEvent::DragOver { .. } => {
                    ctrl.wizard_handle.update(|st, _| st.drag_over_active = true);
                    FilesDropEffect::Copy
                }
                FilesDropEvent::DragLeave => {
                    ctrl.wizard_handle.update(|st, _| st.drag_over_active = false);
                    FilesDropEffect::None
                }
                FilesDropEvent::Drop { files, .. } => {
                    ctrl.wizard_handle.update(|st, _| st.drag_over_active = false);
                    ctrl.append_wizard_sources(files);
                    FilesDropEffect::Copy
                }
            }
        }),
    )
    .ok()
}

fn install_drop_target(
    hwnd: isize,
    controller: &Arc<Mutex<ArchiveWindowController>>,
) -> Option<shell_win32::OleDropTargetGuard> {
    let weak = Arc::downgrade(controller);
    register_files_drop_target(
        hwnd,
        Arc::new(move |ev: FilesDropEvent| {
            let Some(arc) = weak.upgrade() else {
                return FilesDropEffect::None;
            };
            let Ok(ctrl) = arc.lock() else {
                return FilesDropEffect::None;
            };
            match ev {
                FilesDropEvent::DragEnter { .. } | FilesDropEvent::DragOver { .. } => {
                    ctrl.archive_handle.update(|st, _| st.drag_over_active = true);
                    FilesDropEffect::Copy
                }
                FilesDropEvent::DragLeave => {
                    ctrl.archive_handle.update(|st, _| st.drag_over_active = false);
                    FilesDropEffect::None
                }
                FilesDropEvent::Drop { files, .. } => {
                    let strs: Vec<String> = files
                        .into_iter()
                        .map(|p| p.to_string_lossy().into_owned())
                        .collect();
                    let weak_drop = Weak::clone(&weak);
                    ctrl.archive_handle.update(move |st, _| {
                        st.drag_over_active = false;
                        if let Some(a) = weak_drop.upgrade()
                            && let Ok(mut c) = a.lock()
                        {
                            handle_archive_action(
                                &mut c,
                                ArchiveAction::DropPaths(strs),
                                Some(st),
                                &weak_drop,
                            );
                        }
                    });
                    FilesDropEffect::Copy
                }
            }
        }),
    )
    .ok()
}
