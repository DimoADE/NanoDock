#![forbid(unsafe_code)]
#![cfg_attr(not(test), warn(clippy::too_many_lines))]
//! Layer 2 pure-Rust microkernel runtime core (`nano-shell-core`).
//!
//! Owns the bounded [`AppCommandBus`], compile-time [`ShellBuildProfile`] (`Lite` / `Full` /
//! `Custom`), and deterministic [`ShellKernel`] feature lifecycle orchestration with zero Win32
//! or GPU dependencies.

pub mod command_bus;
pub mod kernel;

pub use command_bus::{
    AppCommandBus, AppCommandSender, CommandBusError, DEFAULT_COMMAND_BUS_CAPACITY, DrainReport,
};
pub use kernel::{ShellBuildMode, ShellBuildProfile, ShellKernel};
