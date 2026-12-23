//! Native NanoShot host windows: per-monitor fullscreen capture & annotation overlays,
//! floating borderless topmost pin pool, bidirectional scroll stitcher, region MP4/GIF recorder
//! with live Key/Mouse HUD, 20-item editable history + 10-color palette gallery, multi-engine
//! OCR & on-demand translation worker, and Liquid Glass completion toast bridge.

mod annotation_draft;
mod capture_bridge;
mod controller;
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
mod session_state;
mod stitch_host;
mod toast_bridge;

pub use controller::{NanoShotController, UiDispatcher};
pub use toast_bridge::handle_nanoshot_toast_click;
