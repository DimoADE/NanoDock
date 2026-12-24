//! Offscreen `wgpu` Stage Manager preview renderers (`crates/shell-gpu-preview::stage_manager`).
//!
//! Consumes the pure-CPU layout, 3D projection matrices, and WGSL shaders exported by
//! `shell_ui::stage_manager`.

pub mod preview_flight;
pub mod preview_renderer;

pub use preview_flight::{
    render_stage_manager_5groups_preview_rgba, render_stage_manager_flight_sharpness_rgba,
};
pub use preview_renderer::{
    StagePreviewConfig, render_stage_manager_fan_preview_rgba, render_stage_manager_preview_rgba,
};
