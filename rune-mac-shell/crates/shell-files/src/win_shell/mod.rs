//! Isolated STA Windows Shell worker, volume/known-folder enumeration, and shell actions.

mod actions;
mod context_menu;
mod sta_worker;
mod volumes;

pub use actions::open_in_terminal;
pub use context_menu::default_quick_actions;
pub use sta_worker::StaShellWorker;
pub use volumes::{detect_onedrive_paths, enumerate_known_folders, enumerate_volumes};
