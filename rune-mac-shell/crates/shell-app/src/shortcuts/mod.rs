//! Global shortcut registration, conflict/occupancy detection, and hold-to-open radial menu dispatch.

mod actions;
mod manager;
#[cfg(test)]
mod tests;

pub use manager::{
    ShortcutManager, bootstrap_shortcuts, clear_shortcut_hooks, reload_shortcuts_now,
    set_shortcut_recording_now, shortcut_statuses_now,
};
