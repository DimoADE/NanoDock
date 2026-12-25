//! Stage Manager (台前调度) native Windows host subsystem (`crates/feat-stage-manager/src/host/`).
//!
//! Houses the host bridge trait (`bridge`), 4-thread lock-free bus (`bus`), DirectComposition
//! fullscreen overlay host (`overlay_wnd`), borderless WGC `512x384` mipmap capture pool
//! (`wgc_capture`), background STA 3-tier icon `Texture2DArray` pipeline (`icon_extractor`), WAL
//! named shared-memory watchdog (`shm_watchdog`), zero-flicker proxy handoff (`cloak` +
//! `cloak_reveal`), 7-layer window filter (`filter`), WinEvent pump (`winevent_pump`),
//! multi-monitor mirroring topology (`topology`), low-level mouse seam barrier (`mouse_hook`),
//! and the `MsgWaitForMultipleObjectsEx` orchestrator service (`service`).

pub mod bridge;
pub mod bus;
pub mod cloak;
mod cloak_reveal;
pub mod drag_freeze;
mod drag_overlay;
pub mod filter;
mod flight_ctrl;
mod flight_launch;
pub mod flight_wnd;
mod fullscreen_guard;
pub mod icon_extractor;
pub mod mouse_hook;
mod overlay_scene;
pub mod overlay_shaders;
pub mod overlay_wnd;
pub mod process_watch;
pub mod service;
mod service_events;
mod service_interop;
mod service_render;
mod service_sidebar_input;
pub mod shm_watchdog;
mod sidebar_fan;
mod thumb_fallback;
pub mod topology;
pub mod wgc_capture;
mod wgc_session;
pub mod winevent_pump;

pub use bridge::{
    DefaultStageManagerHostBridge, StageManagerHostBridge, StageOverlayAvoidanceSnapshot,
};
pub use icon_extractor::DockIconLookupFn;
pub use process_watch::{
    StageDockRoute, decide_stage_dock_click_route, resolve_stage_dock_active_flag,
};
pub use service::{DismissPopoversFn, StageManagerHandle, StageManagerService};
pub use shm_watchdog::{parse_watchdog_arg_from_env, run_watchdog_child};

#[cfg(test)]
mod tests;
