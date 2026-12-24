//! Lazy multi-window, multi-tab NanoFiles host window, OLE cross-process drag-and-drop,
//! deterministic `--snap` preview scenes, and NanoDock ecosystem routing predicates.

mod actions;
mod context_commands;
mod controller;
mod events;
mod file_ops;
mod host;
mod instances;
mod mapping;
mod windows;
mod routing;
mod scenes;
mod sidebar;
mod transfer_sync;
mod workspace;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod transfer_sync_tests;

pub use host::window_spec;
