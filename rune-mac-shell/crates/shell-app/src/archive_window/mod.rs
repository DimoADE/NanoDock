//! NanoArchive lazy Rune host windows (`"archive"` & `"archive_hud"`), single-instance IPC
//! with 120ms multi-select batch coalescing, headless console CLI, and Standalone Tool Mode.

mod actions;
mod controller;
mod headless_cli;
mod host;
mod ipc;
mod operations;
mod projection;
mod scenes;
mod standalone;
mod temp_edit;

#[cfg(test)]
mod tests;

pub use headless_cli::run_headless_archive_cli;
pub use host::{start_live_ipc_server, window_specs};
pub use ipc::{ArchiveIpcCommand, try_forward_to_running_instance};
pub use standalone::run_standalone_archive_mode;
