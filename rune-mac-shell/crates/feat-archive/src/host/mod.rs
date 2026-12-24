//! NanoArchive lazy Rune host windows (`"archive"`, `"archive_wizard"`, `"archive_hud"`),
//! single-instance IPC with 120ms multi-select batch coalescing, headless console CLI, and
//! Standalone Tool Mode.

mod actions;
pub mod bridge;
pub mod cli_types;
pub mod controller;
pub mod headless_cli;
pub mod ipc;
mod operations;
pub mod projection;
#[cfg(any(test, feature = "dev-tooling"))]
pub mod scenes;
pub mod standalone;
pub mod temp_edit;
pub mod window_util;
pub mod windows;

#[cfg(test)]
mod tests;

pub use bridge::{ArchiveHostBridge, ArchiveHostDisplayMetrics};
pub use cli_types::{ArchiveCliCommand, ArchiveCliRequest};
pub use controller::{ArchiveHostCommand, ArchiveWindowController};
pub use headless_cli::run_headless_archive_cli;
pub use ipc::{
    ArchiveIpcCommand, ArchiveIpcServer, BATCH_DEBOUNCE_MS, BatchCoalescer, IpcCommandCallback,
    try_forward_to_running_instance,
};
#[cfg(any(test, feature = "dev-tooling"))]
pub use scenes::{
    ARCHIVE_SCENES, HUD_SCENES, WIZARD_SCENES, apply_initial_archive_scene,
    apply_initial_hud_scene, apply_initial_wizard_scene,
};
pub use standalone::{run_standalone_archive_mode, run_standalone_archive_mode_with_bridge};
pub use windows::{ArchiveHostHandle, ArchiveWindowBuildOptions, build_archive_windows};
