#![cfg_attr(not(test), warn(clippy::too_many_lines))]
//! Layer 3 vertical self-contained feature crate for NanoArchive (declarative UI, host controller,
//! single-instance IPC, headless CLI, Standalone Tool Mode, and Layer 2 microkernel contracts).

pub mod feature;
pub mod host;
pub mod ui;

#[cfg(test)]
mod feature_tests;

pub use feature::{
    ARCHIVE_FEATURE_ID, ARCHIVE_SETTINGS_PAGE_ASSOCIATION, ARCHIVE_SETTINGS_PAGE_GENERAL,
    ArchiveFeature,
};
pub use host::{
    ArchiveCliCommand, ArchiveCliRequest, ArchiveHostBridge, ArchiveHostCommand,
    ArchiveHostDisplayMetrics, ArchiveHostHandle, ArchiveIpcCommand, ArchiveIpcServer,
    ArchiveWindowBuildOptions, ArchiveWindowController, BATCH_DEBOUNCE_MS, BatchCoalescer,
    build_archive_windows, run_headless_archive_cli, run_standalone_archive_mode,
    run_standalone_archive_mode_with_bridge, try_forward_to_running_instance,
};
pub use shell_archive;
pub use ui::{
    CompressWizardWindowState, NanoArchiveState, ProgressHudState, archive_view,
    compress_wizard_window_view, progress_hud_view,
};
