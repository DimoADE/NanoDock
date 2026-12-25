//! Native NanoShot host windows decoupled from `shell-app` via [`CaptureHostBridge`]:
//! per-monitor fullscreen capture & annotation overlays, floating borderless topmost pin pool,
//! vertical scroll stitcher, region MP4/GIF recorder with outer selection border & live
//! Key/Mouse HUD, 20-item editable history + 10-color palette gallery, multi-engine OCR &
//! on-demand translation worker, and completion toast bridge.

mod annotation_draft;
#[cfg(test)]
mod annotation_draft_tests;
pub mod bridge;
mod capture_bridge;
pub mod controller;
mod history_host;
mod ocr_worker;
mod overlay_actions;
mod overlay_host;
mod overlay_sync;
mod pin_interaction;
mod pin_pool;
mod record_border;
mod record_host;
mod record_hud;
mod record_worker;
mod session_editing;
mod session_state;
#[cfg(test)]
mod session_state_tests;
mod stitch_host;
pub mod toast_bridge;
mod window_util;

pub use bridge::{
    CaptureDockInsets, CaptureHostBridge, CaptureSurfaceAppearance, CaptureToastPayload,
    HistoryBackdropHandle,
};
pub use controller::{NanoShotController, UiDispatcher};
pub use toast_bridge::handle_nanoshot_toast_click;
