#![forbid(unsafe_code)]
#![cfg_attr(not(test), warn(clippy::too_many_lines))]
//! Offscreen `wgpu` preview renderers decoupled from pure `shell-ui`.
//!
//! Houses:
//! - [`optical_lab`]: 2-Pass offscreen Optical & Physics Lab pipeline (`Pass 1A/1B` backdrop +
//!   Dual-Kawase/Gaussian blur pyramid, `Pass 2` 3D Snell Liquid Glass, `Pass 3` 4x Nearest Loupe).
//! - [`stage_manager`]: Headless `wgpu` Stage Manager 3D card, fan, 5-group, and flight sharpness
//!   preview renderers.

pub mod optical_lab;
pub mod stage_manager;

pub use optical_lab::{
    LAB_LOUPE_CROP_PX, LAB_LOUPE_PX, LAB_STAGE_DIP, LabRenderOutput, LabRenderRequest,
    SpecimenGeometryDip, build_pass1_backdrop_rgba, invalidate_optical_backdrop_caches,
    measure_air_identity_gpu_mae, release_lab_gpu_resources, render_lab_stage_and_loupe,
    render_pure_backdrop_pixels, resolve_specimen_geometry,
};
pub use stage_manager::{
    StagePreviewConfig, render_stage_manager_5groups_preview_rgba,
    render_stage_manager_fan_preview_rgba, render_stage_manager_flight_sharpness_rgba,
    render_stage_manager_preview_rgba,
};
