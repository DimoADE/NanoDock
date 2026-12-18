//! Non-elevated Tier C fallback directory walker and `notify` incremental watcher.

pub mod walk_scanner;
pub mod watcher;

#[cfg(test)]
mod tests;

pub use walk_scanner::{
    default_fallback_roots, normalize_root_mount, path_to_synthetic_fid, scan_fallback_roots,
};
pub use watcher::{FallbackWatcher, apply_fallback_path_event};
