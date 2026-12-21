//! Per-user filesystem folder verbs and optional handling of fresh Explorer windows.
mod association;
mod explorer;
mod service;

pub use association::{registered, restore};
pub use explorer::is_explorer_handoff_in_flight;
pub(crate) use explorer::{on_created, on_shown};
pub use service::{FolderHandler, FolderOpen, dispatch_helper, queue_win_e, update};
