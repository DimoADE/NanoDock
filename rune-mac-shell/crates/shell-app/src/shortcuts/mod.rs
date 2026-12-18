//! Global shortcut registration, conflict/occupancy detection, and hold-to-open radial menu dispatch.

mod actions;
mod manager;

pub use manager::{ShortcutManager, bootstrap_shortcuts};
