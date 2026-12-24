#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! `rune-mac-shell` (`shell-app`) binary entrypoint.
//!
//! All module compilation lives in `shell_app` (`src/lib.rs`) so the binary and every integration
//! test link against one shared library target. This file stays a thin OS bootstrap wrapper
//! owning `windows_subsystem`, the `mimalloc` `#[global_allocator]`, Per-Monitor V2 DPI setup,
//! OLE STA initialization, and top-level live vs. headless dispatch.
#![cfg_attr(not(test), warn(clippy::too_many_lines))]

use mimalloc::MiMalloc;
use shell_app::cli::should_attach_parent_console;
use shell_app::os_services;
use shell_app::startup_metrics;
use shell_compositor::release_thread_backdrop_state;
use shell_win32::{OleThreadGuard, release_thread_tray_uia};
use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};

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

fn main() {
    let dpi_v2_ok = shell_win32::dpi::enable_process_per_monitor_dpi_v2();
    os_services::memory_trim::configure_mimalloc_for_desktop_shell();
    // Isolated short-lived UAC worker entrypoint (`--elevated-worker --pipe <id>` or legacy
    // `--appmgr-elevated <req.json> <res.json>`): exits immediately before any UI, GPU, DComp,
    // or ExplorerGuard initialization.
    let early_args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = shell_appmgr::elevated::dispatch_elevated_worker_cli(&early_args) {
        std::process::exit(code);
    }
    if let Some(code) = shell_app::dispatch_monitor_inspection_helper() {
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
    if let Some(watchdog_pid) =
        os_services::stage_manager::shm_watchdog::parse_watchdog_arg_from_env()
    {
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

    let Some(cli) = shell_app::parse_cli_or_exit(raw_args) else {
        return;
    };

    // Fast single-instance IPC handoff for `--archive-*` GUI commands: forwards in < 20ms
    // when a live NanoDock shell or standalone NanoArchive instance is already running.
    if shell_app::try_forward_archive_gui_command(&cli) {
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
            shell_app::cleanup_main_thread_tls();
            release_thread_backdrop_state();
            release_thread_tray_uia();
        }
    }
    let _main_tls_guard = MainThreadTlsCleanupGuard;

    // Standalone Tool Mode: when invoked with `--archive-*` while NanoDock desktop shell is NOT
    // running, bypass ExplorerGuard, taskbar hiding, Dock, MenuBar, AppBar, and WPN completely.
    if let Some(code) = shell_app::run_standalone_archive_mode_if_requested(&cli) {
        std::process::exit(code);
    }

    let is_headless = cli.is_headless();
    if !is_headless {
        shell_app::run_shell_session(dpi_v2_ok, cli, false);
    } else {
        shell_app::run_shell_session(dpi_v2_ok, cli, true);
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
