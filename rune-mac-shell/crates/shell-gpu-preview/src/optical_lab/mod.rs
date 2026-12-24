//! Offscreen `wgpu` Optical & Physics Laboratory renderer (`crates/shell-gpu-preview::optical_lab`).
//!
//! Re-exports the pure-CPU math, spring physics, and tuning specifications from
//! `shell_ui::optical_lab` alongside the independent 2-Pass offscreen `wgpu` pipeline and
//! `wgpu::FilterMode::Nearest` `4x` Texel Loupe.

pub mod pipeline;

pub use pipeline::{
    LAB_LOUPE_CROP_PX, LAB_LOUPE_PX, LAB_STAGE_DIP, LabRenderOutput, LabRenderRequest,
    SpecimenGeometryDip, build_pass1_backdrop_rgba, invalidate_optical_backdrop_caches,
    measure_air_identity_gpu_mae, release_lab_gpu_resources, render_lab_stage_and_loupe,
    render_pure_backdrop_pixels, resolve_specimen_geometry,
};
pub use shell_ui::optical_lab::{
    AutoFlickSequence, AutoJellyTossSequence, ComponentTuningSpec, CrossSectionRay,
    CrossSectionTrace, DualSpringOscilloscope, FREE_LENS_ANCHOR_ORB_CENTER_DIP,
    FREE_LENS_ANCHOR_ORB_RADIUS_DIP, FREE_LENS_ROAM_LIMIT_DIP, FreeLensJelly2D, LabBackdropKind,
    LabParamId, LabSpecimenKind, LiquidGlassUniforms, OSCILLOSCOPE_CAPACITY, OSCILLOSCOPE_HZ,
    OSCILLOSCOPE_WINDOW_SECS, OpticalSpring1D, OpticalTuning, OscilloscopeSample, PhysicsTuning,
    PopoverArrowAlign, PopoverArrowSide, REDUCE_MOTION_SNAP_SECS, RayConvergence,
    SPRING_SETTLE_POS_EPS, SPRING_SETTLE_VEL_EPS, ShaderDebugView, SurfaceProfile,
    cauchy_rgb_iors, eval_cauchy_shifts_px, eval_normal_3d, eval_snell_shift_px,
    eval_surface_profile, optical_to_uniforms, popover_safe_arrow_offset, refract_3d,
    resolve_component_tuning, rubber_band_asymptotic, smootherstep_with_deriv,
    trace_cross_section_17_rays,
};

#[cfg(test)]
mod tests;
