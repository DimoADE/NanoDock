//! Unified `FilesEngine` service facade and asynchronous UI event protocol.

mod engine;
mod events;
mod ops_v3;
mod preview_ops;
mod search_ops;
mod transfers;
mod vfs_ops;

pub use engine::FilesEngine;
pub use events::{FilesEvent, FilesWakeCallback};
