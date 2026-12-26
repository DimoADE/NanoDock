#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![cfg_attr(not(test), warn(clippy::too_many_lines))]
//! Thin Layer 4 executable entrypoint for NanoDock (`nanodock-app`).
//!
//! Supports multi-profile compilation:
//! - **NanoDock Lite**: `--no-default-features` (core Dock + MenuBar + ControlCenter +
//!   NotificationCenter + Launchpad + Spotlight, zero Layer 3 `feat-*` suites).
//! - **NanoDock Shell-Only**: `--no-default-features --features shell-only` (resident shell with
//!   DesktopWidgets + StageManager + NanoIsland; heavy standalone tools launch out-of-process via
//!   sibling `nanodock-tools.exe`).
//! - **NanoDock Full**: `--no-default-features --features full` (production Full Suite without
//!   offline `dev-tooling` scenes/samples) or default features (Full Suite + `dev-tooling`).

mod profile;

use std::io::Write;

use mimalloc::MiMalloc;
use nano_shell_core::ShellBuildProfile;
use shell_app::cli::{attach_parent_console_on_demand, should_attach_parent_console};
use shell_app::{os_services, startup_metrics};
use shell_compositor::release_thread_backdrop_state;
use shell_win32::{OleThreadGuard, release_thread_tray_uia};

#[global_allocator]
static GLOBAL: MiMalloc = MiMalloc;

const SHELL_ONLY_FEATURES: [&str; 3] = ["feat-widgets", "feat-stage-manager", "feat-island"];

/// Returns `true` when `profile` contains exactly the resident `shell-only` feature trio
/// (`feat-widgets`, `feat-stage-manager`, `feat-island`) with all six standalone tool crates
/// deferred to out-of-process `nanodock-tools.exe`.
#[must_use]
fn is_shell_only_profile(profile: &ShellBuildProfile) -> bool {
    profile.enabled_features.len() == SHELL_ONLY_FEATURES.len()
        && SHELL_ONLY_FEATURES
            .iter()
            .all(|feat| profile.has_feature(feat))
}

/// Classifies a compiled [`ShellBuildProfile`] into its diagnostic mode label
/// (`full` / `shell-only` / `lite` / `custom`).
#[must_use]
fn profile_mode_label(profile: &ShellBuildProfile) -> &'static str {
    if is_shell_only_profile(profile) {
        "shell-only"
    } else {
        profile.mode().as_str()
    }
}

/// Formats the `--print-profile` diagnostic line, preserving `full` / `lite` while labeling
/// the resident out-of-process-tools configuration as `mode=shell-only`.
#[must_use]
fn format_profile_summary(profile: &ShellBuildProfile) -> String {
    let feats = if profile.enabled_features.is_empty() {
        "none".to_owned()
    } else {
        profile.enabled_features.join(",")
    };
    format!(
        "NanoDock {} [mode={}, dev-tooling={}, features={}]",
        profile.version,
        profile_mode_label(profile),
        profile.dev_tooling,
        feats
    )
}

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
        println!("{}", format_profile_summary(&profile::compiled_shell_profile()));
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
    use nano_shell_core::ShellBuildProfile;

    use super::{format_profile_summary, profile_mode_label, should_print_profile};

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

    #[test]
    fn profile_mode_detection_covers_full_shell_only_and_lite() {
        let lite = ShellBuildProfile::new("0.3.0", false, vec![]);
        assert_eq!(profile_mode_label(&lite), "lite");
        assert!(format_profile_summary(&lite).contains("mode=lite"));

        let shell_only = ShellBuildProfile::new(
            "0.3.0",
            false,
            vec!["feat-widgets", "feat-stage-manager", "feat-island"],
        );
        assert_eq!(profile_mode_label(&shell_only), "shell-only");
        assert!(format_profile_summary(&shell_only).contains("mode=shell-only"));

        let full = ShellBuildProfile::new(
            "0.3.0",
            false,
            vec![
                "feat-archive",
                "feat-appmgr",
                "feat-capture",
                "feat-sysmon",
                "feat-search",
                "feat-files",
                "feat-widgets",
                "feat-stage-manager",
                "feat-island",
            ],
        );
        assert_eq!(profile_mode_label(&full), "full");
        assert!(format_profile_summary(&full).contains("mode=full"));

        let compiled = super::profile::compiled_shell_profile();
        let summary = format_profile_summary(&compiled);
        if cfg!(all(
            feature = "feat-archive",
            feature = "feat-appmgr",
            feature = "feat-capture",
            feature = "feat-sysmon",
            feature = "feat-search",
            feature = "feat-files",
            feature = "feat-widgets",
            feature = "feat-stage-manager",
            feature = "feat-island",
        )) {
            assert!(summary.contains("mode=full"));
        } else if cfg!(all(
            feature = "feat-widgets",
            feature = "feat-stage-manager",
            feature = "feat-island",
            not(any(
                feature = "feat-archive",
                feature = "feat-appmgr",
                feature = "feat-capture",
                feature = "feat-sysmon",
                feature = "feat-search",
                feature = "feat-files",
            )),
        )) {
            assert!(summary.contains("mode=shell-only"));
        } else if cfg!(not(any(
            feature = "feat-archive",
            feature = "feat-appmgr",
            feature = "feat-capture",
            feature = "feat-sysmon",
            feature = "feat-search",
            feature = "feat-files",
            feature = "feat-widgets",
            feature = "feat-stage-manager",
            feature = "feat-island",
        ))) {
            assert!(summary.contains("mode=lite"));
        }
    }
}
