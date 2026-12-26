//! Standalone `CaptureHostBridge` adapter and Rune runner for NanoShot (`--tool=shot`).

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use feat_capture::{
    CaptureDockInsets, CaptureHostBridge, CaptureSurfaceAppearance, CaptureToastPayload,
    HistoryBackdropHandle, NanoShotController, ShotHistoryState, ShotOverlayState, ShotPinState,
    ShotRecordHudState, ShotRecordState, ShotStitchState, ShotStitchToolbarState, UiDispatcher,
};
use nano_config::NanoShotPreferences;
use nano_shell_api::ToolLaunchRequest;
use rune::{App, AppHandle, RunOptions};

use super::shared::{StandaloneToolEnv, ToolLifecycleGate, spawn_activation_pump};

/// Grace period (ms) before quitting after the last NanoShot window closes so overlay -> pin /
/// stitch / recorder transitions never race with process shutdown.
const CAPTURE_CLOSE_GRACE_MS: u64 = 450;
/// Watchdog timeout (ms) for one-shot actions (e.g. `clear_history` or empty clipboard pin) that
/// never materialize a visible HWND.
const CAPTURE_NO_WINDOW_WATCHDOG_MS: u64 = 3_500;

struct StandaloneCaptureBridge {
    env: Arc<StandaloneToolEnv>,
    lifecycle: Arc<ToolLifecycleGate>,
    own_hwnds: Mutex<HashSet<isize>>,
}

impl CaptureHostBridge for StandaloneCaptureBridge {
    fn shot_preferences(&self) -> NanoShotPreferences {
        self.env.shot_preferences()
    }

    fn update_record_save_directory(&self, dir: PathBuf) {
        let dir_str = dir.to_string_lossy().into_owned();
        if let Err(err) = self.env.commit_settings(|cfg| {
            cfg.preferences.shot.record_save_directory = dir_str;
            cfg.preferences.shot.normalize();
        }) {
            shell_win32::log_warn(format!("[nanodock-tools:shot] {err}"));
        }
    }

    fn appearance(&self) -> CaptureSurfaceAppearance {
        let (surface_style, allow_screenshots) = self.env.surface_style_and_screenshots();
        CaptureSurfaceAppearance {
            dark: self.env.effective_dark_theme(),
            reduce_transparency: self.env.effective_reduce_transparency(),
            reduce_motion: self.env.effective_reduce_motion(),
            locale: self.env.locale(),
            surface_style,
            allow_screenshots,
        }
    }

    fn dock_insets(&self) -> CaptureDockInsets {
        let cfg = self.env.settings_snapshot();
        CaptureDockInsets {
            auto_hide: cfg.dock_auto_hide,
            active_dock_monitor: 0,
            dock_icon_size_dip: cfg.dock_icon_size_dip,
        }
    }

    fn register_own_hwnd(&self, hwnd: isize) {
        if hwnd != 0 {
            self.own_hwnds
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(hwnd);
            self.lifecycle.on_window_opened(hwnd);
        }
    }

    fn unregister_own_hwnd(&self, hwnd: isize) {
        if hwnd != 0 {
            self.own_hwnds
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&hwnd);
            self.lifecycle.on_window_closed(hwnd);
        }
    }

    fn own_hwnds(&self) -> Vec<isize> {
        self.own_hwnds
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .copied()
            .collect()
    }

    fn publish_toast(&self, payload: CaptureToastPayload) {
        if !payload.body.is_empty() {
            shell_win32::log_warn(format!("[NanoShot] {}: {}", payload.title, payload.body));
        }
    }

    fn reveal_in_files(&self, dir: PathBuf, _select: Option<PathBuf>) -> bool {
        self.env.open_dir_in_sibling_files(dir)
    }

    fn attach_overlay_compositor(&self, app: App<ShotOverlayState>) -> App<ShotOverlayState> {
        app.compositor(macos_optical::OpticalCompositor::new())
    }

    fn attach_pin_compositor(&self, app: App<ShotPinState>) -> App<ShotPinState> {
        app.compositor(macos_optical::OpticalCompositor::new())
    }

    fn attach_history_compositor(
        &self,
        app: App<ShotHistoryState>,
        _wake_handle: AppHandle<ShotHistoryState>,
    ) -> (App<ShotHistoryState>, Option<Box<dyn HistoryBackdropHandle>>) {
        (app.compositor(macos_optical::OpticalCompositor::new()), None)
    }

    fn attach_stitch_compositor(&self, app: App<ShotStitchState>) -> App<ShotStitchState> {
        app.compositor(macos_optical::OpticalCompositor::new())
    }

    fn attach_stitch_toolbar_compositor(
        &self,
        app: App<ShotStitchToolbarState>,
    ) -> App<ShotStitchToolbarState> {
        app.compositor(macos_optical::OpticalCompositor::new())
    }

    fn attach_record_compositor(&self, app: App<ShotRecordState>) -> App<ShotRecordState> {
        app.compositor(macos_optical::OpticalCompositor::new())
    }

    fn attach_record_hud_compositor(
        &self,
        app: App<ShotRecordHudState>,
    ) -> App<ShotRecordHudState> {
        app.compositor(macos_optical::OpticalCompositor::new())
    }
}

fn dispatch_shot_action(ctrl: &Arc<NanoShotController>, action: Option<&str>) {
    match action
        .map(|s| s.trim().to_ascii_lowercase())
        .as_deref()
    {
        None | Some("" | "capture" | "region") => ctrl.start_region_capture(),
        Some("pin" | "pin_clipboard" | "pin-clipboard") => ctrl.pin_from_clipboard(),
        Some("toggle_pins" | "toggle-pins") => ctrl.toggle_all_pins_visibility(),
        Some("restore_pin" | "restore-pin") => ctrl.restore_last_closed_pin(),
        Some("history" | "open_history" | "open-history") => ctrl.open_history_panel(),
        Some("toggle_history" | "toggle-history") => ctrl.toggle_history_panel(),
        Some("clear_history" | "clear-history") => ctrl.clear_history(),
        Some(_) => ctrl.start_region_capture(),
    }
}

pub(crate) fn run(
    env: Arc<StandaloneToolEnv>,
    req: ToolLaunchRequest,
    rx: Receiver<ToolLaunchRequest>,
) -> i32 {
    let lifecycle = ToolLifecycleGate::new(CAPTURE_CLOSE_GRACE_MS);
    let bridge: Arc<dyn CaptureHostBridge> = Arc::new(StandaloneCaptureBridge {
        env,
        lifecycle: Arc::clone(&lifecycle),
        own_hwnds: Mutex::new(HashSet::new()),
    });

    let initial_action = req.shot_action.clone();
    let ctrl_slot: Arc<Mutex<Option<Arc<NanoShotController>>>> = Arc::new(Mutex::new(None));
    let ctrl_for_factory = Arc::clone(&ctrl_slot);
    let gate_for_factory = Arc::clone(&lifecycle);

    let run_res = rune::try_run_windows_with_args(
        RunOptions::default(),
        Vec::<String>::new(),
        move |_displays| {
            let anchor = gate_for_factory.build_anchor_spec();
            let gate_disp = Arc::clone(&gate_for_factory);
            let dispatcher: UiDispatcher = Arc::new(move |task| {
                gate_disp.dispatch_on_ui_thread(task);
            });
            let controller = NanoShotController::new(bridge, dispatcher);

            let ctrl_init = Arc::clone(&controller);
            gate_for_factory.dispatch_on_ui_thread(Box::new(move || {
                dispatch_shot_action(&ctrl_init, initial_action.as_deref());
            }));

            let gate_watchdog = Arc::clone(&gate_for_factory);
            let _ = std::thread::Builder::new()
                .name("nanodock-tools-shot-watchdog".to_owned())
                .spawn(move || {
                    std::thread::sleep(Duration::from_millis(CAPTURE_NO_WINDOW_WATCHDOG_MS));
                    if !gate_watchdog.ever_opened() {
                        gate_watchdog.quit();
                    }
                });

            let ctrl_for_ipc = Arc::clone(&controller);
            spawn_activation_pump(rx, Arc::clone(&gate_for_factory), move |next| {
                dispatch_shot_action(&ctrl_for_ipc, next.shot_action.as_deref());
            });

            if let Ok(mut slot) = ctrl_for_factory.lock() {
                *slot = Some(controller);
            }
            vec![anchor]
        },
    );

    if let Ok(mut slot) = ctrl_slot.lock()
        && let Some(ctrl) = slot.take()
    {
        ctrl.shutdown();
    }

    match run_res {
        Ok(()) => 0,
        Err(err) => {
            shell_win32::log_warn(format!("[nanodock-tools:shot] runtime error: {err}"));
            1
        }
    }
}
