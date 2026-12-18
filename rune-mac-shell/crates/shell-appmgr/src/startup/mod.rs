//! Unified Windows startup governance (Registry Run, Startup Folder, Scheduled Tasks, Services).

pub mod approval;
pub mod matching;
pub mod registry_run;
pub mod tasks_services;

#[cfg(test)]
mod tests;

pub use approval::{
    current_windows_filetime_u64, decode_startup_approved_enabled,
    decode_startup_approved_filetime, encode_startup_approved_bytes,
};
pub use matching::{associate_startup_entry_to_app, is_protected_service_or_task};
pub use registry_run::{
    collect_registry_and_folder_startup_entries, set_registry_or_folder_startup_enabled,
};
pub use tasks_services::{list_all_startup_entries, set_startup_entry_enabled};
