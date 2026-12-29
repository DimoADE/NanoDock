//! Decoupled multi-window, multi-tab NanoFiles host controller, `FilesHostBridge` trait,
//! OLE cross-process drag-and-drop, deterministic `--snap` scenes, and routing predicates.

mod actions;
mod bridge;
mod context_commands;
mod controller;
mod events;
mod file_ops;
mod fs_v2;
mod instances;
mod mapping;
mod ops_v3;
mod preview_v4;
mod preview_v4_map;
mod preview_v4_ql;
mod routing;
#[cfg(any(test, feature = "dev-tooling"))]
mod scenes;
#[cfg(any(test, feature = "dev-tooling"))]
mod scenes_ql;
mod search_v2;
mod sidebar;
mod transfer_sync;
mod window_host;
mod windows;
mod workspace;

#[cfg(test)]
mod module1_fs_tests;
#[cfg(test)]
mod module2_sr_tests;
#[cfg(test)]
mod module3_op_tests;
#[cfg(test)]
mod module4_ql_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod transfer_sync_tests;

pub use bridge::{
    DirectorySearchServiceAdapter, FilesHostBridge, HeadlessFilesHostBridge,
    TARGET_ARCHIVE_FEATURE_ID, extract_win32_hwnd, present_window_handle,
};
pub use controller::FilesWindowController;
pub use window_host::{FilesHostHandle, FilesWindowBuildOptions, build_files_window};
pub use mapping::{
    build_breadcrumbs, build_sidebar_entries, display_name_for_entry, format_file_size,
    format_status_text, format_unix_timestamp, kind_label_for_entry, map_entry_icon_kind,
    map_file_entry, map_preview_content, map_shelf_item, map_transfer_progress,
    tab_title_for_location,
};
pub use routing::{
    compute_drop_effect, default_initial_directory, map_new_file_templates, map_sort_field,
    map_terminal_kind, map_view_mode, should_route_dock_finder_to_files,
    should_route_radial_explorer_to_files, should_route_spotlight_to_files, to_engine_sort,
};
#[cfg(any(test, feature = "dev-tooling"))]
pub use scenes::{FILES_SCENES, FilesSceneEntry, apply_initial_scene};
