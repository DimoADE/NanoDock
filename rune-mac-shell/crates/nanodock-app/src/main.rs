#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![cfg_attr(not(test), warn(clippy::too_many_lines))]
//! Thin Layer 4 executable entrypoint for NanoDock (`nanodock-app`).
//!
//! Supports dual-mode compilation:
//! - **NanoDock Lite**: `--no-default-features` (core Dock + MenuBar + ControlCenter +
//!   NotificationCenter + Launchpad + Spotlight, zero Layer 3 `feat-*` suites).
//! - **NanoDock Full**: `--no-default-features --features full` (production Full Suite without
//!   offline `dev-tooling` scenes/samples) or default features (Full Suite + `dev-tooling`).

mod profile;

use std::io::Write;

use mimalloc::MiMalloc;
use shell_app::cli::{attach_parent_console_on_demand, should_attach_parent_console};
use shell_app::{os_services, startup_metrics};
use shell_compositor::release_thread_backdrop_state;
use shell_win32::{OleThreadGuard, release_thread_tray_uia};

#[global_allocator]
static GLOBAL: MiMalloc = MiMalloc;

/// Returns `true` when `--print-profile` should be handled directly as an early diagnostic exit:
/// either as the very first CLI argument, or when `--archive-cli`, `--widget-audit`, and
/// `-h`/`--help` are not present.
#[must_use]
fn should_print_profile(args: &[String]) -> bool {
    if args.first().is_some_and(|a| a == "--print-profile") {
        return true;
    }
    let mut saw_print_profile = false;
    for arg in args {
        match arg.as_str() {
            "--archive-cli" | "--widget-audit" | "-h" | "--help" => return false,
            "--print-profile" => saw_print_profile = true,
            _ => {}
        }
    }
    saw_print_profile
}

fn dispatch_early_helpers(early_args: &[String]) -> Option<i32> {
    if let Some(code) = shell_app::dispatch_elevated_worker_cli(early_args) {
        return Some(code);
    }
    if let Some(code) = shell_app::dispatch_monitor_inspection_helper() {
        return Some(code);
    }
    if let Some(code) = shell_win32::folder_handler::dispatch_helper() {
        return Some(code);
    }
    if let Some(code) = shell_win32::autostart::dispatch_helper() {
        return Some(code);
    }
    if let Some(code) = shell_win32::dispatch_taskmgr_ifeo_helper() {
        return Some(code);
    }
    if let Some(code) = shell_win32::dispatch_win_key_relay_helper() {
        return Some(code);
    }
    shell_app::features::stage_manager_bridge::try_run_watchdog_child_from_env();
    None
}

fn main() {
    let dpi_v2_ok = shell_win32::dpi::enable_process_per_monitor_dpi_v2();
    os_services::memory_trim::configure_mimalloc_for_desktop_shell();

    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = dispatch_early_helpers(&raw_args) {
        std::process::exit(code);
    }
    startup_metrics::mark_process_start();

    if should_print_profile(&raw_args) {
        attach_parent_console_on_demand();
        println!("{}", profile::compiled_shell_profile().summary_line());
        let _ = std::io::stdout().flush();
        return;
    }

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
    if shell_app::try_forward_archive_gui_command(&cli) {
        return;
    }

    let _ole_main_guard = match OleThreadGuard::init() {
        Ok(guard) => Some(guard),
        Err(err) => {
            eprintln!("[nanodock-app] OleThreadGuard::init failed: {err}");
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

    if let Some(code) = shell_app::run_standalone_archive_mode_if_requested(&cli) {
        std::process::exit(code);
    }

    let is_headless = cli.is_headless();
    shell_app::run_shell_session(dpi_v2_ok, cli, is_headless);
}

#[cfg(test)]
mod tests {
    use super::should_print_profile;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn print_profile_triggers_as_first_arg_or_without_conflicting_subcommands() {
        assert!(should_print_profile(&args(&["--print-profile"])));
        assert!(should_print_profile(&args(&[
            "--print-profile",
            "--extra"
        ])));
        assert!(should_print_profile(&args(&[
            "--lang",
            "en-US",
            "--print-profile"
        ])));
        assert!(!should_print_profile(&args(&[
            "--archive-cli",
            "list",
            "--print-profile"
        ])));
        assert!(!should_print_profile(&args(&[
            "--help",
            "--print-profile"
        ])));
        assert!(!should_print_profile(&args(&["-h", "--print-profile"])));
        assert!(!should_print_profile(&args(&["--keep-taskbar"])));
    }
}
