//! NanoAppManager lazy Rune host window (`"app_manager"`), decoupled `AppMgrHostBridge`,
//! backend inventory/action controller, on-demand UAC elevation routing, and offline scenes.

mod actions;
pub mod bridge;
pub mod controller;
mod enricher;
pub mod window;
mod operations;
mod projection;
#[cfg(any(test, feature = "dev-tooling"))]
pub mod scenes;

#[cfg(test)]
mod tests;

pub use bridge::{
    AppMgrFocusRequest, AppMgrHostBridge, extract_win32_hwnd, present_window_handle,
    strip_aumid_prefix, submit_mta,
};
pub use controller::AppMgrWindowController;
pub use window::{AppMgrLaunchConfig, build_app_and_controller, build_window_spec};
#[cfg(any(test, feature = "dev-tooling"))]
pub use scenes::{APPMGR_SCENES, AppMgrSceneEntry, apply_initial_appmgr_scene};
