//! Decoupled Win32/Rune host controller, `SearchHostBridge`, `NanoFilesSearchAdapter`,
//! and async query coordinator for NanoSearch.

pub mod actions;
pub mod adapter;
pub mod bridge;
mod query;
#[cfg(any(test, feature = "dev-tooling"))]
pub mod scenes;
pub mod window;

pub use actions::{
    copy_result_path, install_or_start_service_elevated, load_quicklook_text, open_result_path,
    open_terminal_at, resolve_reveal_target, resolve_service_exe_path, reveal_result_path,
    trash_result_path, uninstall_service_elevated,
};
pub use adapter::{
    NanoFilesSearchAdapter, build_engine_config, default_frecency_path, default_snapshot_path,
};
pub use bridge::{
    HeadlessSearchHostBridge, SearchHostBridge, extract_win32_hwnd, present_window_handle,
    submit_mta,
};
#[cfg(any(test, feature = "dev-tooling"))]
pub use scenes::{SEARCH_SCENES, SearchSceneEntry, apply_initial_search_scene};
pub use window::{SearchHostHandle, build_search_window};
