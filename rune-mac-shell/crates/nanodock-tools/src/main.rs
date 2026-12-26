#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![cfg_attr(not(test), warn(clippy::too_many_lines))]
//! Standalone on-demand Tier 4 multi-tool executable (`nanodock-tools`).
//!
//! Runs NanoFiles, NanoArchive, NanoMonitor, NanoAppManager, NanoSearch, and NanoShot in an
//! isolated child process so heavy COM/WinRT/GPU resources and heap fragmentation are reclaimed
//! 100% by Windows as soon as the tool's windows close.

mod bridges;
mod ipc;
mod standalone_window;

use std::ffi::c_long;
use std::io::Write;
use std::sync::Once;

use mimalloc::MiMalloc;
use nano_shell_api::{OutOfProcessToolKind, ToolLaunchRequest};
use shell_compositor::release_thread_backdrop_state;
use shell_win32::{OleThreadGuard, release_thread_tray_uia};
use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};

#[global_allocator]
static GLOBAL: MiMalloc = MiMalloc;

/// `mi_option_purge_decommits` enum ordinal from `mimalloc` v3 (`mimalloc.h`).
const MI_OPTION_PURGE_DECOMMITS: libmimalloc_sys::mi_option_t = 5;
/// `mi_option_purge_delay` enum ordinal from `mimalloc` v3 (`mimalloc.h`).
const MI_OPTION_PURGE_DELAY: libmimalloc_sys::mi_option_t = 15;
/// `mi_option_arena_purge_mult` enum ordinal from `mimalloc` v3 (`mimalloc.h`).
const MI_OPTION_ARENA_PURGE_MULT: libmimalloc_sys::mi_option_t = 24;

const _: () = {
    assert!(MI_OPTION_PURGE_DECOMMITS + 1 == libmimalloc_sys::mi_option_large_os_pages);
    assert!(MI_OPTION_PURGE_DELAY + 1 == libmimalloc_sys::mi_option_use_numa_nodes);
    assert!(MI_OPTION_ARENA_PURGE_MULT < libmimalloc_sys::_mi_option_last);
};

const MIMALLOC_PURGE_DELAY_MS: c_long = 250;
const MIMALLOC_ARENA_PURGE_MULT: c_long = 1;

fn configure_mimalloc_for_tool_process() {
    static CONFIGURED: Once = Once::new();
    CONFIGURED.call_once(|| {
        // SAFETY: Guarded by `Once` and executed at single-threaded process startup before
        // background worker threads spawn; option ordinals are checked against `libmimalloc-sys`.
        unsafe {
            libmimalloc_sys::mi_option_set_enabled(MI_OPTION_PURGE_DECOMMITS, true);
            libmimalloc_sys::mi_option_set(MI_OPTION_PURGE_DELAY, MIMALLOC_PURGE_DELAY_MS);
            libmimalloc_sys::mi_option_set(MI_OPTION_ARENA_PURGE_MULT, MIMALLOC_ARENA_PURGE_MULT);
        }
    });
}

fn attach_parent_console_on_demand() {
    // SAFETY: Best-effort attachment for CLI diagnostics (`--help`, `--print-tools`, parse errors)
    // when invoked from an interactive terminal with `windows_subsystem = "windows"`.
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CliAction {
    PrintTools,
    PrintHelp,
    PrintVersion,
    Launch(ToolLaunchRequest),
}

fn parse_cli_action(args: &[String]) -> Result<CliAction, String> {
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help") {
        return Ok(CliAction::PrintHelp);
    }
    if args.iter().any(|a| a == "-V" || a == "--version") {
        return Ok(CliAction::PrintVersion);
    }
    if args.iter().any(|a| a == "--print-tools") {
        return Ok(CliAction::PrintTools);
    }
    ToolLaunchRequest::from_cli_args(args).map(CliAction::Launch)
}

fn format_tools_listing() -> String {
    OutOfProcessToolKind::ALL
        .iter()
        .map(|kind| kind.as_cli_name())
        .collect::<Vec<_>>()
        .join("\n")
}

fn format_help_text() -> String {
    let tools = OutOfProcessToolKind::ALL
        .iter()
        .map(|k| k.as_cli_name())
        .collect::<Vec<_>>()
        .join(" | ");
    format!(
        "NanoDock Standalone Tools ({version})\n\
         Usage:\n\
         \x20 nanodock-tools --tool=<{tools}> [OPTIONS]\n\
         \x20 nanodock-tools --print-tools\n\
         \x20 nanodock-tools --help | --version\n\
         \n\
         Options:\n\
         \x20 --parent-pid=<pid>              Owning shell process ID\n\
         \x20 --session=<tag>                 Single-instance IPC session tag\n\
         \x20 --path=<path>                   Initial directory or archive path\n\
         \x20 --tab=<index>                   Initial tab index (e.g. NanoMonitor)\n\
         \x20 --query=<text>                  Initial search query or app focus target\n\
         \x20 --shot-action=<action>          NanoShot action (capture|pin|history|...)\n\
         \x20 --theme=<dark|light>            Override effective theme polarity\n\
         \x20 --reduce-transparency=<0|1>     Override Reduce Transparency mode\n\
         \x20 --locale=<code|zh-CN|en-US|...> Override UI locale\n",
        version = env!("CARGO_PKG_VERSION")
    )
}

fn resolve_session_tag(req: &ToolLaunchRequest) -> String {
    if let Some(tag) = req.session_tag.as_deref()
        && !tag.trim().is_empty()
    {
        return tag.trim().to_owned();
    }
    std::env::var("USERNAME")
        .ok()
        .filter(|u| !u.trim().is_empty())
        .unwrap_or_else(|| "default".to_owned())
}

fn main() {
    let _dpi_v2_ok = shell_win32::dpi::enable_process_per_monitor_dpi_v2();
    configure_mimalloc_for_tool_process();

    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    let req = match parse_cli_action(&raw_args) {
        Ok(CliAction::PrintTools) => {
            attach_parent_console_on_demand();
            println!("{}", format_tools_listing());
            let _ = std::io::stdout().flush();
            return;
        }
        Ok(CliAction::PrintHelp) => {
            attach_parent_console_on_demand();
            print!("{}", format_help_text());
            let _ = std::io::stdout().flush();
            return;
        }
        Ok(CliAction::PrintVersion) => {
            attach_parent_console_on_demand();
            println!("nanodock-tools {}", env!("CARGO_PKG_VERSION"));
            let _ = std::io::stdout().flush();
            return;
        }
        Ok(CliAction::Launch(req)) => req,
        Err(err) => {
            attach_parent_console_on_demand();
            eprintln!("[nanodock-tools] {err}\n\n{}", format_help_text());
            let _ = std::io::stderr().flush();
            std::process::exit(2);
        }
    };

    let session_tag = resolve_session_tag(&req);
    if ipc::try_forward_to_existing(&req, &session_tag) {
        return;
    }

    let _ole_guard = match OleThreadGuard::init() {
        Ok(guard) => Some(guard),
        Err(err) => {
            shell_win32::log_warn(format!("[nanodock-tools] OleThreadGuard::init failed: {err}"));
            None
        }
    };
    struct MainThreadTlsCleanupGuard;
    impl Drop for MainThreadTlsCleanupGuard {
        fn drop(&mut self) {
            release_thread_backdrop_state();
            release_thread_tray_uia();
        }
    }
    let _tls_guard = MainThreadTlsCleanupGuard;

    let (server, activation_rx) = match ipc::start_activation_server(req.tool, &session_tag) {
        Ok((srv, rx)) => (Some(srv), rx),
        Err(err) => {
            shell_win32::log_warn(format!(
                "[nanodock-tools] activation IPC listener unavailable for {}: {err}",
                req.tool.as_cli_name()
            ));
            let (_tx, rx) = std::sync::mpsc::channel();
            (None, rx)
        }
    };

    let exit_code = bridges::run_tool(req, activation_rx);
    drop(server);
    drop(_tls_guard);
    drop(_ole_guard);
    if exit_code != 0 {
        std::process::exit(exit_code);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vec_args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn cli_action_dispatches_help_version_print_tools_and_all_six_tools() {
        assert_eq!(parse_cli_action(&vec_args(&[])), Ok(CliAction::PrintHelp));
        assert_eq!(
            parse_cli_action(&vec_args(&["--help"])),
            Ok(CliAction::PrintHelp)
        );
        assert_eq!(
            parse_cli_action(&vec_args(&["-h"])),
            Ok(CliAction::PrintHelp)
        );
        assert_eq!(
            parse_cli_action(&vec_args(&["--version"])),
            Ok(CliAction::PrintVersion)
        );
        assert_eq!(
            parse_cli_action(&vec_args(&["--print-tools"])),
            Ok(CliAction::PrintTools)
        );

        let listing = format_tools_listing();
        let listed: Vec<&str> = listing.lines().collect();
        assert_eq!(
            listed,
            vec!["files", "archive", "sysmon", "appmgr", "search", "shot"]
        );

        for kind in OutOfProcessToolKind::ALL {
            let arg = format!("--tool={}", kind.as_cli_name());
            let parsed = parse_cli_action(&vec_args(&[&arg, "--session=s1"]))
                .expect("valid tool launch");
            match parsed {
                CliAction::Launch(req) => {
                    assert_eq!(req.tool, kind);
                    assert_eq!(req.session_tag.as_deref(), Some("s1"));
                }
                other => panic!("unexpected action {other:?}"),
            }
        }
        assert!(parse_cli_action(&vec_args(&["--tool=nonexistent"])).is_err());
    }

    #[test]
    fn mimalloc_configuration_applies_250ms_purge_delay() {
        configure_mimalloc_for_tool_process();
        // SAFETY: Read-only option queries after `Once` initialization.
        unsafe {
            assert!(libmimalloc_sys::mi_option_is_enabled(
                MI_OPTION_PURGE_DECOMMITS
            ));
            assert_eq!(
                libmimalloc_sys::mi_option_get(MI_OPTION_PURGE_DELAY),
                MIMALLOC_PURGE_DELAY_MS
            );
        }
    }
}
