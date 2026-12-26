//! Offscreen `wgpu` Stage Manager 3D preview pipeline (`crates/feat-stage-manager/src/preview/`).
//!
//! Consumes the pure-CPU layout, 3D projection matrices, and WGSL shaders exported by `crate::ui`,
//! and integrates [`macos_optical`] quality tier detection / device-cache eviction with
//! [`nano_core::RenderRuntimeSignals`] and TDR device-lost broadcast recovery.

pub mod preview_flight;
pub mod preview_renderer;
pub mod runtime;

pub use preview_flight::{
    render_stage_manager_5groups_preview_rgba,
    render_stage_manager_5groups_preview_rgba_with_runtime,
    render_stage_manager_flight_sharpness_rgba,
    render_stage_manager_flight_sharpness_rgba_with_runtime,
};
pub use preview_renderer::{
    StagePreviewConfig, render_stage_manager_fan_preview_rgba,
    render_stage_manager_fan_preview_rgba_with_runtime, render_stage_manager_preview_rgba,
    render_stage_manager_preview_rgba_with_runtime,
};
pub use runtime::{
    STAGE_PREVIEW_IDLE_RELEASE_SECS, StagePreviewQualityBudget, StagePreviewRuntime,
    global_preview_runtime, notify_preview_device_lost, optical_level_from_tier,
    optical_tier_from_level, release_idle_preview_device, release_preview_device_now,
    should_release_idle_device,
};
