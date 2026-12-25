//! Full-duplex Coding Agents approval center, tool descriptor, hook answer serializer,
//! process-ancestry terminal focus, and one-click Claude/Codex/OpenCode/Shell hook installer.
//!
//! Adapted from ReUI (`MIT OR Apache-2.0`).

pub mod answer;
mod card_builder;
#[cfg(test)]
mod card_builder_tests;
pub mod describe;
pub mod install;
pub mod queue;
pub mod terminal;

pub use install::{
    HookTarget, detect_hook_install_status, locate_bridge_executable, toggle_hook_install,
};
pub use queue::ApprovalCenter;
pub use terminal::{focus_origin, is_origin_in_front, pick_terminal_window};
