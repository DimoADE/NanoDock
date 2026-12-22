#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! `rune-mac-shell` (`shell-app`) — Daily-driver macOS-inspired MenuBar, Liquid Glass Dock,
//! Sequoia Bento Control Center, Shared Frosted-Glass Popovers, and `Alt + Space` Spotlight Search
//! for Windows 11 (22H2–25H2).
//!
//! Four-Window Rune Architecture (`rune::try_run_windows_with_args`):
//! 1. `"menubar"`   — Fixed `28 DIP` top bar with live Win11 24H2 `NotifyIconSettings` + WIC PNG
//!    system tray, icon-only Volume & Control Center triggers, and `SPI_SETWORKAREA` reservation.
//! 2. `"dock"`      — `128 DIP` bottom transparent overlay with `PinStore`, vertical divider + live
//!    Recycle Bin, localized context menus, Smart Auto-Hide (`true` default), and `WM_NCHITTEST`
//!    click-through.
//! 3. `"popover"`   — Non-activating (`WS_EX_NOACTIVATE`) vibrant (`BackdropStyle::popover()`)
//!    frosted-glass surface for dropdown menus, Sequoia Bento Control Center (`中文 | EN`), and
//!    About This PC, dismissed automatically by `OutsideClickDismissGuard`.
//! 4. `"spotlight"` — Focus-acquiring (`no_activate = false`) `620 DIP` Spotlight launcher toggled
//!    via `--launcher-hotkey` (default `Alt+Space`), dismissed automatically by `FocusDismissSubclass`.
#![cfg_attr(not(test), warn(clippy::too_many_lines))]

mod app;
mod appmgr_window;
mod apps_launcher;
mod archive_window;
mod cli;
mod files_window;
mod genie_actor;
mod island_window;
mod layout;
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
mod multi_monitor;
mod onboarding_window;
pub mod os_services;
mod popovers;
mod radial_menu;
mod search_window;
mod spotlight;
mod settings_window;
mod shortcuts;
mod shot_window;
mod startup_metrics;
mod state;
mod tray_diag;
mod updater;
mod watchdog;
mod widgets;

use std::sync::Arc;

use mimalloc::MiMalloc;
use rune::RunOptions;
use shell_compositor::release_thread_backdrop_state;
use shell_win32::{
    ExplorerGuard, ExplorerGuardOptions, OleThreadGuard, emergency_restore_all,
    release_thread_tray_uia,
};
use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};

use crate::cli::should_attach_parent_console;

#[cfg(test)]
use crate::app::dock_compositor::DockCompositorState;

use host_bundle::ShellHostBundle;

/// Use Microsoft's `mimalloc` (v3) as the process-wide Rust global allocator for lower
/// lock contention across UI, compositor, and background Win32 polling threads and faster
/// small/medium frame allocations.
#[global_allocator]
static GLOBAL: MiMalloc = MiMalloc;

/// Attaches the parent terminal console on demand when CLI/diagnostic flags (`--help`, `--snap`,
/// `--benchmark-startup`, etc.) are passed to the Release `windows_subsystem = "windows"` binary.
#[inline]
fn attach_parent_console_on_demand() {
    // SAFETY: `ATTACH_PARENT_PROCESS` attaches standard handles to an invoking terminal if one
    // exists, and harmlessly returns an error when launched without a parent console or when
    // stdout/stderr are already redirected to pipes.
    let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

/// Defers hiding native Windows taskbars until Dock Frame 0 completes `surface.present()`.
#[inline]
fn hide_native_taskbars_on_frame0(guard: &ExplorerGuard) -> bool {
    guard.hide_taskbars_now()
}

fn main() {
    let dpi_v2_ok = shell_win32::dpi::enable_process_per_monitor_dpi_v2();
    os_services::memory_trim::configure_mimalloc_for_desktop_shell();
    if let Some(code) = monitor_window::dispatch_inspection_helper() {
        std::process::exit(code);
    }
    if let Some(code) = shell_win32::folder_handler::dispatch_helper() {
        std::process::exit(code);
    }
    if let Some(code) = shell_win32::autostart::dispatch_helper() {
        std::process::exit(code);
    }
    if let Some(code) = shell_win32::dispatch_taskmgr_ifeo_helper() {
        std::process::exit(code);
    }
    if let Some(code) = shell_win32::dispatch_win_key_relay_helper() {
        std::process::exit(code);
    }
    if let Some(watchdog_pid) = os_services::stage_manager::shm_watchdog::parse_watchdog_arg_from_env() {
        os_services::stage_manager::shm_watchdog::run_watchdog_child(watchdog_pid);
        return;
    }
    startup_metrics::mark_process_start();

    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    if raw_args.iter().any(|a| a == shell_win32::OPEN_MONITOR_FLAG)
        && !raw_args.iter().any(|a| a == shell_win32::RESTORE_TASKMGR_FLAG)
        && shell_win32::signal_open_monitor_in_running_instance()
    {
        return;
    }
    if should_attach_parent_console(&raw_args) {
        attach_parent_console_on_demand();
    }

    let Some(cli) = startup::parse_cli_or_exit(raw_args) else {
        return;
    };

    // On-demand UAC helper for NanoAppManager (`--appmgr-elevated <req.json> <res.json>`):
    // runs strictly headless and exits immediately without touching Explorer, taskbar, or GPU.
    if let Some((ref req, ref res)) = cli.appmgr_elevated_files {
        std::process::exit(shell_appmgr::elevated::run_elevated_helper_files(req, res));
    }

    // Fast single-instance IPC handoff for `--archive-*` GUI commands: forwards in < 20ms
    // when a live NanoDock shell or standalone NanoArchive instance is already running.
    if cli.has_archive_gui_command()
        && let Some(ref action) = cli.archive_action
        && archive_window::try_forward_to_running_instance(&archive_window::ArchiveIpcCommand::from(
            action.clone(),
        ))
    {
        return;
    }

    // Lock the main UI thread into OLE STA before GPU/DX12 drivers or WinRT Composition can
    // implicitly initialize COM as MTA (`COINIT_MULTITHREADED`) and break Dock `RegisterDragDrop`.
    let _ole_main_guard = match OleThreadGuard::init() {
        Ok(guard) => Some(guard),
        Err(err) => {
            eprintln!("[shell-app] OleThreadGuard::init failed: {err}");
            None
        }
    };
    struct MainThreadTlsCleanupGuard;
    impl Drop for MainThreadTlsCleanupGuard {
        fn drop(&mut self) {
            startup::cleanup_main_thread_tls();
            release_thread_backdrop_state();
            release_thread_tray_uia();
        }
    }
    let _main_tls_guard = MainThreadTlsCleanupGuard;

    // Standalone Tool Mode: when invoked with `--archive-*` while NanoDock desktop shell is NOT
    // running, bypass ExplorerGuard, taskbar hiding, Dock, MenuBar, AppBar, and WPN completely.
    if let Some(action) = cli.archive_action.clone() {
        std::process::exit(archive_window::run_standalone_archive_mode(action, &cli));
    }

    let is_headless = cli.is_headless();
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

    let want_hide_desktop_icons = !is_headless && (cli.hide_desktop_icons || preferences.hide_desktop);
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
mod allocator_tests {
    use std::alloc::{GlobalAlloc, Layout};

    #[test]
    fn mimalloc_global_allocator_handles_aligned_and_cross_thread_allocations() {
        let small: Vec<u8> = (0..1024).map(|i| (i & 0xFF) as u8).collect();
        assert_eq!(small.len(), 1024);

        let large = vec![0xA5u8; 2 * 1024 * 1024];
        assert_eq!(large[0], 0xA5);
        assert_eq!(large[large.len() - 1], 0xA5);

        // Exercise cross-thread free path (mimalloc deferred thread-local free list).
        let handle = std::thread::spawn(move || {
            assert_eq!(small[1023], 0xFF);
            drop(small);
            drop(large);
            vec![42u64; 4096]
        });
        let returned = handle.join().expect("allocator worker thread");
        assert_eq!(returned.len(), 4096);
        assert_eq!(returned[0], 42);

        // Exercise high-alignment allocation directly on GLOBAL.
        let layout = Layout::from_size_align(4096, 256).expect("valid layout");
        // SAFETY: `layout` has non-zero size and power-of-two alignment; matching `dealloc` follows.
        unsafe {
            let ptr = super::GLOBAL.alloc_zeroed(layout);
            assert!(!ptr.is_null());
            assert_eq!((ptr as usize) % 256, 0);
            assert_eq!(*ptr, 0);
            super::GLOBAL.dealloc(ptr, layout);
        }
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
        atomic_set_window_rect_px_unlocked, dock_backdrop_region,
    };
    use crate::app::tray_hover::is_cursor_inside_tray_popup_below_menubar;
    use crate::layout::validate_surface_size_px;
    use crate::multi_monitor::compute_monitor_shell_layout;

    use super::*;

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
        let clipped_reg =
            dock_backdrop_region(mid_retract, canvas_h).expect("clipped backdrop");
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
