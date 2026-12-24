//! Standalone Tool Mode for NanoArchive when invoked while the NanoDock desktop shell is NOT running.
//!
//! Strictly bypasses `ExplorerGuard`, taskbar hiding, Dock, MenuBar, AppBar, and WPN takeover:
//! initializes ONLY the `"archive"`, `"archive_wizard"`, and `"archive_hud"` Rune windows + local
//! IPC coalescer, executes the requested archive command, and exits cleanly once all windows close.

use std::sync::{Arc, Mutex};

use nano_i18n::UiLocale;
use rune::{RunOptions, WindowSpec};
use shell_win32::{ShellSettingsStore, detect_system_locale, query_primary_monitor_metrics};

use crate::ui::{
    NANOARCHIVE_DEFAULT_SIZE, NANOARCHIVE_MIN_SIZE, NANOARCHIVE_WIZARD_MIN_SIZE,
    NANOARCHIVE_WIZARD_SIZE,
};

use super::bridge::{ArchiveHostBridge, ArchiveHostDisplayMetrics};
use super::cli_types::ArchiveCliRequest;
use super::controller::{ArchiveHostCommand, host_cmd_from_cli};
use super::window_util::{
    hud_window_options, standalone_window_options, system_to_ui_locale,
};
use super::windows::{ArchiveHostHandle, build_apps_and_controller};

/// Launches NanoArchive in Standalone Tool Mode without touching the Windows taskbar or desktop shell.
pub fn run_standalone_archive_mode(request: ArchiveCliRequest) -> i32 {
    run_standalone_archive_mode_with_bridge(request, None)
}

/// Launches NanoArchive in Standalone Tool Mode with an optional [`ArchiveHostBridge`] (e.g. to
/// attach the workspace's optical compositor or DWM borderless polish).
pub fn run_standalone_archive_mode_with_bridge(
    request: ArchiveCliRequest,
    bridge: Option<Arc<dyn ArchiveHostBridge>>,
) -> i32 {
    let store = ShellSettingsStore::load_or_default();
    let cfg = store.settings();
    let prefs = cfg.preferences.archive.clone();
    let locale = request
        .locale_override
        .or_else(|| UiLocale::from_code(&cfg.language))
        .unwrap_or_else(|| system_to_ui_locale(detect_system_locale()));
    let dark = match cfg.preferences.theme {
        1 => false,
        2 => true,
        _ => !shell_win32::read_apps_use_light_theme(),
    };
    let reduce_tp = shell_win32::query_system_reduce_transparency();
    let tiled_sidebar = cfg.preferences.tiled_sidebar;

    let gpu_pref = match cfg.preferences.renderer {
        1 => rune::wgpu::PowerPreference::HighPerformance,
        _ => rune::wgpu::PowerPreference::None,
    };
    rune::set_gpu_power_preference(gpu_pref);

    let mon = query_primary_monitor_metrics();
    let metrics = ArchiveHostDisplayMetrics {
        monitor_origin: mon.origin_phys,
        monitor_size_px: (mon.size_phys.0.max(1) as u32, mon.size_phys.1.max(1) as u32),
        scale: (mon.scale as f32).max(0.5),
    };

    let initial_cmd = host_cmd_from_cli(request.command);
    let hud_first = matches!(
        initial_cmd,
        ArchiveHostCommand::Extract { .. } | ArchiveHostCommand::QuickCompress { .. }
    );
    let wizard_first = matches!(initial_cmd, ArchiveHostCommand::CompressUi(_));

    let handle_slot: Arc<Mutex<Option<ArchiveHostHandle>>> = Arc::new(Mutex::new(None));
    let handle_for_factory = Arc::clone(&handle_slot);

    let run_res = rune::try_run_windows_with_args(
        RunOptions::default(),
        Vec::<String>::new(),
        move |_displays| {
            let (archive_app, wizard_app, hud_app, controller) = build_apps_and_controller(
                bridge,
                prefs,
                locale,
                dark,
                reduce_tp,
                tiled_sidebar,
                false,
                true,
                None,
            );

            let host_handle = ArchiveHostHandle::from_controller(controller, false);
            if let Err(err) = host_handle.start_live_ipc_server() {
                shell_win32::log_warn(format!("NanoArchive standalone IPC start failed: {err}"));
            }
            host_handle.dispatch_host_command(initial_cmd);

            if let Ok(mut slot) = handle_for_factory.lock() {
                *slot = Some(host_handle);
            }

            let archive_spec = WindowSpec::from_app("archive", archive_app)
                .options(standalone_window_options(
                    metrics,
                    NANOARCHIVE_DEFAULT_SIZE,
                    NANOARCHIVE_MIN_SIZE,
                    !hud_first && !wizard_first,
                    false,
                ))
                .boxed();
            let wizard_spec = WindowSpec::from_app("archive_wizard", wizard_app)
                .options(standalone_window_options(
                    metrics,
                    NANOARCHIVE_WIZARD_SIZE,
                    NANOARCHIVE_WIZARD_MIN_SIZE,
                    wizard_first,
                    false,
                ))
                .boxed();
            let hud_spec = WindowSpec::from_app("archive_hud", hud_app)
                .options(hud_window_options(metrics, hud_first, false))
                .boxed();
            vec![archive_spec, wizard_spec, hud_spec]
        },
    );

    if let Ok(mut slot) = handle_slot.lock()
        && let Some(host_handle) = slot.take()
    {
        host_handle.shutdown();
    }

    match run_res {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("[nanoarchive-standalone] runtime error: {err}");
            1
        }
    }
}
