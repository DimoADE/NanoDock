//! Standalone `ArchiveHostBridge` adapter and Rune runner for NanoArchive (`--tool=archive`).

use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

use feat_archive::{
    ArchiveHostBridge, ArchiveHostDisplayMetrics, ArchiveHostHandle, ArchiveWindowBuildOptions,
    CompressWizardWindowState, NanoArchiveState, ProgressHudState, build_archive_windows,
};
use nano_config::NanoArchivePreferences;
use nano_i18n::UiLocale;
use nano_shell_api::ToolLaunchRequest;
use rune::{App, RunOptions};

use crate::standalone_window;

use super::shared::{StandaloneToolEnv, ToolLifecycleGate, spawn_activation_pump};

struct StandaloneArchiveBridge {
    env: Arc<StandaloneToolEnv>,
    lifecycle: Arc<ToolLifecycleGate>,
}

impl ArchiveHostBridge for StandaloneArchiveBridge {
    fn archive_preferences(&self) -> NanoArchivePreferences {
        self.env.archive_preferences()
    }

    fn save_archive_preferences(&self, prefs: &NanoArchivePreferences) {
        let updated = prefs.clone();
        if let Err(err) = self.env.commit_settings(|cfg| {
            cfg.preferences.archive = updated;
            cfg.preferences.archive.normalize();
        }) {
            shell_win32::log_warn(format!("[nanodock-tools:archive] {err}"));
        }
    }

    fn locale(&self) -> UiLocale {
        self.env.locale()
    }

    fn effective_dark_theme(&self) -> bool {
        self.env.effective_dark_theme()
    }

    fn effective_reduce_transparency(&self) -> bool {
        self.env.effective_reduce_transparency()
    }

    fn tiled_sidebar(&self) -> bool {
        self.env.tiled_sidebar()
    }

    fn display_metrics(&self) -> ArchiveHostDisplayMetrics {
        let m = self.env.display_metrics();
        ArchiveHostDisplayMetrics {
            monitor_origin: m.monitor_origin,
            monitor_size_px: m.monitor_size_px,
            scale: m.scale,
        }
    }

    fn open_folder_in_nanofiles(&self, dir: PathBuf) -> bool {
        self.env.open_dir_in_sibling_files(dir)
    }

    fn notify_own_app_shown(&self, hwnd: isize) {
        self.lifecycle.on_window_opened(hwnd);
    }

    fn notify_own_app_closed(&self, hwnd: isize) {
        self.lifecycle.on_window_closed(hwnd);
    }

    fn register_own_hwnd(&self, hwnd: isize) {
        self.lifecycle.on_window_opened(hwnd);
    }

    fn unregister_own_hwnd(&self, hwnd: isize) {
        self.lifecycle.on_window_closed(hwnd);
    }

    fn attach_archive_compositor(&self, app: App<NanoArchiveState>) -> App<NanoArchiveState> {
        app.compositor(macos_optical::OpticalCompositor::new())
    }

    fn attach_wizard_compositor(
        &self,
        app: App<CompressWizardWindowState>,
    ) -> App<CompressWizardWindowState> {
        app.compositor(macos_optical::OpticalCompositor::new())
    }

    fn attach_hud_compositor(&self, app: App<ProgressHudState>) -> App<ProgressHudState> {
        app.compositor(macos_optical::OpticalCompositor::new())
    }

    fn prepare_standalone_window(&self, hwnd: isize) -> bool {
        standalone_window::prepare_window(hwnd);
        true
    }
}

pub(crate) fn run(
    env: Arc<StandaloneToolEnv>,
    req: ToolLaunchRequest,
    rx: Receiver<ToolLaunchRequest>,
) -> i32 {
    let lifecycle = ToolLifecycleGate::new(150);
    let bridge: Arc<dyn ArchiveHostBridge> = Arc::new(StandaloneArchiveBridge {
        env,
        lifecycle: Arc::clone(&lifecycle),
    });

    let initial_path = req.initial_path.map(PathBuf::from);
    let host_slot: Arc<Mutex<Option<ArchiveHostHandle>>> = Arc::new(Mutex::new(None));
    let host_for_factory = Arc::clone(&host_slot);
    let gate_for_factory = Arc::clone(&lifecycle);

    let run_res = rune::try_run_windows_with_args(
        RunOptions::default(),
        Vec::<String>::new(),
        move |_displays| {
            let anchor = gate_for_factory.build_anchor_spec();
            let (specs, host) = build_archive_windows(
                bridge,
                ArchiveWindowBuildOptions {
                    archive_visible: false,
                    wizard_visible: false,
                    hud_visible: false,
                    headless: false,
                    initial_scene: None,
                },
            );
            if let Err(err) = host.start_live_ipc_server() {
                shell_win32::log_warn(format!(
                    "[nanodock-tools:archive] WM_COPYDATA IPC start failed: {err}"
                ));
            }
            match initial_path {
                Some(path) => host.open_archive(path),
                None => host.open_hub(),
            }

            let host_for_ipc = host.clone();
            spawn_activation_pump(rx, Arc::clone(&gate_for_factory), move |next| {
                match next.initial_path {
                    Some(path) if !path.is_empty() => host_for_ipc.open_archive(PathBuf::from(path)),
                    _ => host_for_ipc.open_hub(),
                }
            });

            if let Ok(mut slot) = host_for_factory.lock() {
                *slot = Some(host);
            }

            let mut windows = Vec::with_capacity(4);
            windows.push(anchor);
            windows.extend(specs);
            windows
        },
    );

    if let Ok(mut slot) = host_slot.lock()
        && let Some(host) = slot.take()
    {
        host.shutdown();
    }

    match run_res {
        Ok(()) => 0,
        Err(err) => {
            shell_win32::log_warn(format!("[nanodock-tools:archive] runtime error: {err}"));
            1
        }
    }
}
