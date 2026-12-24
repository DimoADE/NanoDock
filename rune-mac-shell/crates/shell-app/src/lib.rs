//! `rune-mac-shell` (`shell-app`) library root — exposes the desktop shell module tree once so
//! both the `shell-app` binary and all integration tests link against a single compiled rlib
//! instead of re-compiling `src/` modules via `#[path = "../src/..."]`.
#![cfg_attr(not(test), warn(clippy::too_many_lines))]

mod app;
mod appmgr_window;
pub mod apps_launcher;
mod archive_window;
pub mod cli;
mod files_window;
pub mod genie_actor;
mod island_window;
pub mod layout;
#[path = "main/desktop_sync.rs"]
mod desktop_sync;
#[path = "main/embedded_tray_tap.rs"]
mod embedded_tray_tap;
#[path = "main/host_bundle.rs"]
mod host_bundle;
#[path = "main/overlay_apps.rs"]
mod overlay_apps;
#[path = "main/post_frame0_bootstrap.rs"]
mod post_frame0_bootstrap;
#[path = "main/stage_bootstrap.rs"]
mod stage_bootstrap;
#[path = "main/startup.rs"]
mod startup;
#[path = "main/surface_apps.rs"]
mod surface_apps;
#[path = "main/teardown.rs"]
mod teardown;
#[path = "main/ui_callbacks.rs"]
mod ui_callbacks;
#[path = "main/window_specs.rs"]
mod window_specs;
mod monitor_window;
pub mod multi_monitor;
mod onboarding_window;
pub mod os_services;
pub mod popovers;
mod radial_menu;
mod search_window;
pub mod spotlight;
mod settings_window;
mod shortcuts;
mod shot_window;
pub mod startup_metrics;
pub mod state;
mod tray_diag;
mod updater;
pub mod watchdog;
pub mod widgets;

use std::sync::Arc;

use rune::RunOptions;
use shell_win32::{ExplorerGuard, ExplorerGuardOptions, emergency_restore_all};

use crate::cli::ShellCliArgs;
use crate::host_bundle::ShellHostBundle;

/// Defers hiding native Windows taskbars until Dock Frame 0 completes `surface.present()`.
#[inline]
fn hide_native_taskbars_on_frame0(guard: &ExplorerGuard) -> bool {
    guard.hide_taskbars_now()
}

/// Dispatches the elevated NanoMonitor inspection helper subcommand if requested on CLI.
pub fn dispatch_monitor_inspection_helper() -> Option<i32> {
    monitor_window::dispatch_inspection_helper()
}

/// Parses CLI arguments or exits cleanly for `--help` / `--version` / parse errors.
pub fn parse_cli_or_exit(raw_args: Vec<String>) -> Option<ShellCliArgs> {
    startup::parse_cli_or_exit(raw_args)
}

/// Attempts fast single-instance IPC handoff for `--archive-*` GUI commands.
pub fn try_forward_archive_gui_command(cli: &ShellCliArgs) -> bool {
    cli.has_archive_gui_command()
        && cli.archive_action.as_ref().is_some_and(|action| {
            archive_window::try_forward_to_running_instance(
                &archive_window::ArchiveIpcCommand::from(action.clone()),
            )
        })
}

/// Runs standalone NanoArchive tool mode if `--archive-*` was requested, returning exit code.
pub fn run_standalone_archive_mode_if_requested(cli: &ShellCliArgs) -> Option<i32> {
    cli.archive_action
        .clone()
        .map(|action| archive_window::run_standalone_archive_mode(action, cli))
}

/// Releases main-thread TLS guards before `OleUninitialize`.
pub fn cleanup_main_thread_tls() {
    startup::cleanup_main_thread_tls();
}

/// Runs the four-window Rune desktop shell (or headless tooling) session and guarantees full
/// Explorer / taskbar / workarea restoration on exit.
pub fn run_shell_session(dpi_v2_ok: bool, cli: ShellCliArgs, is_headless: bool) {
    let mut launch_cfg = startup::resolve_launch_config(&cli);

    let (settings_store, initial_locale, initial_dock_auto_hide) =
        startup::load_initial_settings_and_locale(&cli, is_headless);
    let preferences = &settings_store.settings().preferences;
    let gpu_power_preference = match preferences.renderer {
        1 => rune::wgpu::PowerPreference::HighPerformance,
        _ => rune::wgpu::PowerPreference::None,
    };
    rune::set_gpu_power_preference(gpu_power_preference);

    let _desktop_session_lock = if !is_headless {
        match startup::init_live_gpu_logger_and_handoff(
            dpi_v2_ok,
            &cli,
            launch_cfg.benchmark_startup_ms,
        ) {
            Ok(lock) => lock,
            Err(err) => {
                shell_win32::log_warn(format!(
                    "shell-app pid={} aborting startup because exclusive desktop handoff failed: {err}",
                    std::process::id()
                ));
                return;
            }
        }
    } else {
        None
    };

    launch_cfg.want_hide_taskbar &= preferences.hide_taskbar;

    // Safety Guard #1: ALWAYS install panic + Ctrl+C/close/logoff/shutdown restoration hooks and
    // capture the original primary monitor `SPI_GETWORKAREA` BEFORE touching Explorer or AppBars.
    // Atomic Handoff (Req 2): engage `ExplorerGuard` with `defer_taskbar_hide: true` so the
    // native Windows taskbar stays visible until Dock Frame 0 finishes `surface.present()`!
    ExplorerGuard::install_panic_and_ctrlc_hooks();
    startup::setup_live_wpn_and_workarea_guards(
        &cli,
        is_headless,
        launch_cfg.wpn_takeover_enabled && preferences.notifications,
    );

    let want_hide_desktop_icons =
        !is_headless && (cli.hide_desktop_icons || preferences.hide_desktop);
    let _explorer_guard: Option<Arc<ExplorerGuard>> =
        if cli.should_engage_explorer_guard() || want_hide_desktop_icons {
            match ExplorerGuard::engage(ExplorerGuardOptions {
                hide_taskbar: launch_cfg.want_hide_taskbar,
                hide_desktop_icons: want_hide_desktop_icons,
                defer_taskbar_hide: true,
            }) {
                Ok(guard) => Some(Arc::new(guard)),
                Err(err) => {
                    eprintln!("[shell-app] ExplorerGuard::engage failed: {err}");
                    None
                }
            }
        } else {
            None
        };
    let explorer_guard_for_frame0 = (!cli.keep_taskbar)
        .then(|| _explorer_guard.as_ref().map(Arc::downgrade))
        .flatten();

    let hosts = ShellHostBundle::new(launch_cfg.hotkey_label.clone(), is_headless);
    let hosts_for_factory = hosts.clone();

    let run_result = rune::try_run_windows_with_args(
        RunOptions::default(),
        cli.rune_args,
        move |displays| {
            let surface = surface_apps::build_shell_surface_apps(
                displays,
                is_headless,
                &launch_cfg,
                settings_store,
                initial_locale,
                initial_dock_auto_hide,
                explorer_guard_for_frame0,
                hide_native_taskbars_on_frame0,
                &hosts_for_factory,
            );
            let tray_hover_session = ui_callbacks::wire_all_ui_callbacks(
                is_headless,
                launch_cfg.is_virtual_desktop,
                &surface,
                &hosts_for_factory,
            );
            if !is_headless {
                post_frame0_bootstrap::spawn_post_frame0_bootstrap(
                    &launch_cfg,
                    &surface,
                    &hosts_for_factory,
                );
            }
            window_specs::build_all_window_specs(
                is_headless,
                &launch_cfg,
                surface,
                &hosts_for_factory,
                &tray_hover_session,
            )
        },
    );

    let replace_listener = teardown::stop_bootstrap_and_teardown_hosts(hosts);
    drop(_explorer_guard);

    // Unconditionally sweep the emergency restore registry on live exit so taskbar, desktop icons,
    // AppBar, and original primary monitor `SPI_GETWORKAREA` are ALWAYS restored.
    if !is_headless {
        emergency_restore_all();
    }
    // Release `Local\RuneMacShellReplaceEvent` and `Local\RuneMacShellDesktopSessionMutex` strictly
    // AFTER all Explorer/taskbar restoration completes so a replacing instance never collides with
    // our teardown.
    drop(replace_listener);
    drop(_desktop_session_lock);

    if let Err(err) = run_result {
        shell_win32::log_warn(format!(
            "shell-app pid={} runtime exited with error: {err}",
            std::process::id()
        ));
        eprintln!("[shell-app] runtime exited with error: {err}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod three_monitor_core_tests {
    use std::collections::HashSet;

    use shell_ui::{DockBoundsDip, DockLayoutConfig};
    use shell_win32::{
        ExternalTrayPopupDetector, HoverGeoContext, MonitorMetrics, ScreenRectPx, TrayStableKey,
    };

    use crate::app::dock_compositor::{
        DockCompositorState, atomic_set_window_rect_px_unlocked, dock_backdrop_region,
    };
    use crate::app::tray_hover::is_cursor_inside_tray_popup_below_menubar;
    use crate::layout::validate_surface_size_px;
    use crate::multi_monitor::compute_monitor_shell_layout;

    #[test]
    fn dock_backdrop_region_clips_strictly_at_canvas_bottom_during_retraction() {
        let canvas_h = 156.0_f32;
        let resting = DockBoundsDip {
            x: 100.0,
            y: 86.0,
            width: 640.0,
            height: 64.0,
            radius: 18.0,
        };
        let region = dock_backdrop_region(resting, canvas_h).expect("visible backdrop");
        assert_eq!((region.x, region.y), (resting.x, resting.y));
        assert_eq!((region.width, region.height), (resting.width, resting.height));
        assert_eq!(region.corner_radius, resting.radius);

        // Mid-retraction (translate_y pushes pill partially past canvas bottom): backdrop must
        // clip strictly to canvas_h (0 px bleed into bottom secondary monitor).
        let mid_retract = DockBoundsDip {
            y: 120.0,
            ..resting
        };
        let clipped_reg = dock_backdrop_region(mid_retract, canvas_h).expect("clipped backdrop");
        assert!(
            clipped_reg.y + clipped_reg.height <= canvas_h + 1e-3,
            "mid-retract backdrop bottom {} exceeded canvas_h {}",
            clipped_reg.y + clipped_reg.height,
            canvas_h
        );

        // Fully retracted below canvas_h: returns None so HostBackdrop is hidden completely.
        let hidden = DockBoundsDip {
            y: canvas_h + 20.0,
            ..resting
        };
        assert!(dock_backdrop_region(hidden, canvas_h).is_none());
    }

    #[test]
    fn dock_compositor_metadata_update_handles_mixed_dpi_and_negative_x_without_locking_swp() {
        let mut comp = DockCompositorState::new();
        let left_metrics = MonitorMetrics::from_raw(-1920, 0, 0, 1080, 96);
        let left_layout = compute_monitor_shell_layout(left_metrics, 9, DockLayoutConfig::default());
        let (x, y, w, h) = left_layout
            .dock_hwnd_target_rect_px()
            .expect("valid left target rect");
        assert!(x >= -1920 && x + w <= 0);
        assert_eq!(y + h, 1080);

        comp.apply_layout_metadata_only(left_layout, (x, y), (w, h), 1.0);
        assert_eq!(comp.window_pos_px, (x, y));
        assert_eq!(comp.window_size_px, (w, h));
        assert!((comp.dpi_scale - 1.0).abs() < 1e-4);

        // Invalid zero/oversized dimensions must be rejected cleanly before SetWindowPos.
        assert!(!validate_surface_size_px(0, 100));
        assert!(!validate_surface_size_px(100, 0));
        assert!(!validate_surface_size_px(16_385, 100));
        assert!(validate_surface_size_px(w as u32, h as u32));
        assert!(!atomic_set_window_rect_px_unlocked(0, x, y, w, h, true));
    }

    #[test]
    fn tray_menubar_bottom_6dip_horizontal_glide_does_not_false_match_inside_popup() {
        let mut detector = ExternalTrayPopupDetector::new();
        let key = TrayStableKey::normalize_raw(r"c:\program files\argus\argusmonitor.exe#1");
        let mut tree = HashSet::new();
        tree.insert(4100);
        detector.begin_hover(key, 4100, 0x4100, tree, &[]);

        // MenuBar is `[0, 0, 1920, 28]` at 1.0x DPI, and custom flyout is flush against its
        // bottom edge (`top == 28`).
        let menubar_1x = ScreenRectPx::new(0, 0, 1920, 28);
        let icon_rect_1x = ScreenRectPx::new(1720, 0, 1744, 28);
        let flush_popup = shell_win32::TopLevelWindowInfo {
            hwnd: 0x9901,
            pid: 4100,
            owner_hwnd: 0x4100,
            rect: ScreenRectPx::new(1580, 28, 1880, 260),
            style: shell_win32::TRAY_POPUP_WS_POPUP,
            ex_style: shell_win32::TRAY_POPUP_WS_EX_TOOLWINDOW,
            is_visible: true,
            cloaked: 0,
            is_menu_class: false,
        };
        let geo = HoverGeoContext {
            icon_rect_px: icon_rect_1x,
            cursor_px: (1732, 14),
            menubar_rect_px: menubar_1x,
            dpi_scale: 1.0,
        };
        assert!(detector.evaluate(&[flush_popup], geo).is_some());

        let margin_px = 6;
        // Horizontal glide along the bottom 6 DIP of the MenuBar (`y = 24..27`): raw margin expands
        // upward into `[22, 28)`, so the helper MUST return `false` to prevent suppressing
        // `NIN_POPUPCLOSE` while moving horizontally toward adjacent icons / Control Center / Clock.
        assert!(detector.is_cursor_inside_active_popup_with_margin((1760, 24), margin_px));
        assert!(!is_cursor_inside_tray_popup_below_menubar(
            &detector,
            (1760, 24),
            menubar_1x,
            margin_px
        ));
        assert!(!is_cursor_inside_tray_popup_below_menubar(
            &detector,
            (1820, 27),
            menubar_1x,
            margin_px
        ));

        // Crossing downward past `menubar.bottom` (`y >= 28`) across a small seam or inside the
        // flyout MUST return `true` so `NIN_POPUPCLOSE` stays protected.
        assert!(is_cursor_inside_tray_popup_below_menubar(
            &detector,
            (1732, 28),
            menubar_1x,
            margin_px
        ));
        assert!(is_cursor_inside_tray_popup_below_menubar(
            &detector,
            (1732, 120),
            menubar_1x,
            margin_px
        ));

        // Moving outside both MenuBar and flyout returns `false`.
        assert!(!is_cursor_inside_tray_popup_below_menubar(
            &detector,
            (1100, 600),
            menubar_1x,
            margin_px
        ));
    }
}
