//! Standalone Tool Mode for NanoArchive when invoked while the NanoDock desktop shell is NOT running.
//!
//! Strictly bypasses `ExplorerGuard`, taskbar hiding, Dock, MenuBar, AppBar, and WPN takeover:
//! initializes ONLY the `"archive"` and `"archive_hud"` Rune windows + local IPC coalescer,
//! executes the requested archive command, and exits cleanly once the window(s) close.

use std::sync::Arc;

use rune::{RunOptions, WindowOptions, WindowSpec};
use shell_ui::UiLocale;
use shell_ui::archive::{
    NANOARCHIVE_DEFAULT_SIZE, NANOARCHIVE_MIN_SIZE, NANOARCHIVE_WIZARD_MIN_SIZE,
    NANOARCHIVE_WIZARD_SIZE,
};
use shell_win32::{ShellSettingsStore, detect_system_locale, query_primary_monitor_metrics};

use crate::cli::{ArchiveCliAction, ShellCliArgs};
use crate::state::system_to_ui_locale;

use super::controller::{host_cmd_from_cli, host_cmd_from_ipc};
use super::host::{build_apps_and_controller, hud_window_options};
use super::ipc::ArchiveIpcServer;

/// Launches NanoArchive in Standalone Tool Mode without touching the Windows taskbar or desktop shell.
pub fn run_standalone_archive_mode(action: ArchiveCliAction, cli: &ShellCliArgs) -> i32 {
    let store = ShellSettingsStore::load_or_default();
    let cfg = store.settings();
    let prefs = cfg.preferences.archive.clone();
    let locale = cli
        .parsed_locale()
        .ok()
        .flatten()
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

    let metrics = query_primary_monitor_metrics();
    let scale = (metrics.scale as f32).max(0.5);
    let origin = metrics.origin_phys;
    let mon_size = (metrics.size_phys.0.max(1) as u32, metrics.size_phys.1.max(1) as u32);

    let initial_cmd = host_cmd_from_cli(action);
    let hud_first = matches!(
        initial_cmd,
        super::controller::ArchiveHostCommand::Extract { .. }
            | super::controller::ArchiveHostCommand::QuickCompress { .. }
    );
    let wizard_first = matches!(
        initial_cmd,
        super::controller::ArchiveHostCommand::CompressUi(_)
    );

    let ipc_holder: Arc<std::sync::Mutex<Option<ArchiveIpcServer>>> =
        Arc::new(std::sync::Mutex::new(None));
    let ipc_for_factory = Arc::clone(&ipc_holder);

    let run_res = rune::try_run_windows_with_args(RunOptions::default(), Vec::<String>::new(), move |_displays| {
        let (archive_app, wizard_app, hud_app, controller) = build_apps_and_controller(
            None,
            prefs,
            locale,
            dark,
            reduce_tp,
            tiled_sidebar,
            false,
            true,
            None,
        );

        let weak_ipc = Arc::downgrade(&controller);
        if let Ok(server) = ArchiveIpcServer::start(Arc::new(move |ipc_cmd| {
            if let Some(arc) = weak_ipc.upgrade()
                && let Ok(mut ctrl) = arc.lock()
            {
                ctrl.dispatch_host_command(host_cmd_from_ipc(ipc_cmd), &weak_ipc);
            }
        })) && let Ok(mut slot) = ipc_for_factory.lock()
        {
            *slot = Some(server);
        }

        let weak_init = Arc::downgrade(&controller);
        if let Ok(mut ctrl) = controller.lock() {
            ctrl.dispatch_host_command(initial_cmd, &weak_init);
        }

        let archive_spec = WindowSpec::from_app("archive", archive_app)
            .options(standalone_centered_options(
                origin,
                mon_size,
                scale,
                NANOARCHIVE_DEFAULT_SIZE,
                NANOARCHIVE_MIN_SIZE,
                !hud_first && !wizard_first,
            ))
            .boxed();
        let wizard_spec = WindowSpec::from_app("archive_wizard", wizard_app)
            .options(standalone_centered_options(
                origin,
                mon_size,
                scale,
                NANOARCHIVE_WIZARD_SIZE,
                NANOARCHIVE_WIZARD_MIN_SIZE,
                wizard_first,
            ))
            .boxed();
        let hud_spec = WindowSpec::from_app("archive_hud", hud_app)
            .options(hud_window_options(origin, mon_size, scale, hud_first, false))
            .boxed();
        vec![archive_spec, wizard_spec, hud_spec]
    });

    if let Ok(mut slot) = ipc_holder.lock() {
        slot.take();
    }

    match run_res {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("[nanoarchive-standalone] runtime error: {err}");
            1
        }
    }
}

fn standalone_centered_options(
    origin: (i32, i32),
    mon_size: (u32, u32),
    scale: f32,
    default_size: (f32, f32),
    min_size: (f32, f32),
    visible: bool,
) -> WindowOptions {
    let w = (default_size.0 * scale).round() as u32;
    let h = (default_size.1 * scale).round() as u32;
    let x = origin.0 + mon_size.0.saturating_sub(w) as i32 / 2;
    let y = origin.1 + mon_size.1.saturating_sub(h) as i32 / 2;
    let mut opts = WindowOptions::default()
        .transparent(true)
        .borderless(true)
        .always_on_top(false)
        .resizable(true)
        .min_size(min_size)
        .position((x, y))
        .visible(visible)
        .windows(|win| {
            win.tool_window(false)
                .skip_taskbar(false)
                .no_activate(false)
                .composition_topmost(false)
                .undecorated_shadow(false)
        });
    opts.physical_size = Some((w, h));
    opts
}
