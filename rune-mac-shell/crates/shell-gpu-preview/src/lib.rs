#![forbid(unsafe_code)]
#![cfg_attr(not(test), warn(clippy::too_many_lines))]
//! Offscreen `wgpu` Optical & Physics Lab preview renderer decoupled from pure `shell-ui`.
//!
//! Stage Manager 3D preview pipelines now live in Layer 3 `crates/feat-stage-manager/src/preview/`.

pub mod optical_lab;

pub use optical_lab::{
    LAB_LOUPE_CROP_PX, LAB_LOUPE_PX, LAB_STAGE_DIP, LabRenderOutput, LabRenderRequest,
    SpecimenGeometryDip, build_pass1_backdrop_rgba, invalidate_optical_backdrop_caches,
    measure_air_identity_gpu_mae, release_lab_gpu_resources, render_lab_stage_and_loupe,
    render_pure_backdrop_pixels, resolve_specimen_geometry,
};
