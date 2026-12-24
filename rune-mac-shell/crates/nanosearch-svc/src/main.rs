//! Minimal read-only Windows Service for NanoSearch (`nanosearch-svc`).
//!
//! Supported CLI modes:
//! - `--install`   : Registers and starts `NanoSearchService` in the Windows SCM (requires elevation).
//! - `--uninstall` : Stops and deletes `NanoSearchService` from the Windows SCM (requires elevation).
//! - `--console`   : Runs the Named Pipe server in foreground console mode for debugging.
//! - *(no args)*   : Connects to the Windows Service Control Manager dispatcher.

#![cfg_attr(not(test), warn(clippy::too_many_lines))]

mod pipe_io;
mod pipe_server;
mod security;
mod service_loop;
mod volume_actor;
mod volume_whitelist;

#[cfg(test)]
mod tests;

use std::process::ExitCode;

fn main() -> ExitCode {
    let arg = std::env::args().nth(1);
    let result = match arg.as_deref() {
        Some("--install") => service_loop::install_service(),
        Some("--uninstall") => service_loop::uninstall_service(),
        Some("--console") => service_loop::run_console(),
        Some("--help" | "-h") => {
            eprintln!("Usage: nanosearch-svc [--install | --uninstall | --console]");
            return ExitCode::SUCCESS;
        }
        Some(other) => {
            eprintln!("Unknown argument: {other}");
            eprintln!("Usage: nanosearch-svc [--install | --uninstall | --console]");
            return ExitCode::FAILURE;
        }
        None => service_loop::run_as_windows_service(),
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("nanosearch-svc error: {err}");
            ExitCode::FAILURE
        }
    }
}
