//! macOS 27 Optical & Physics Laboratory (`crates/shell-ui::optical_lab`).
//!
//! Pure-CPU module housing the dual-track [`ComponentTuningSpec`] architecture, exact shared
//! CPU/WGSL 5-profile analytic heightfield & 3D Snell refraction equations, and momentum-inheriting
//! [`OpticalSpring1D`] with `120Hz` [`DualSpringOscilloscope`]. The offscreen GPU preview pipeline
//! lives in `crates/shell-gpu-preview::optical_lab`.

pub mod math;
pub mod physics;
pub mod spec;

pub use math::{
    CrossSectionRay, CrossSectionTrace, RayConvergence, cauchy_rgb_iors, eval_cauchy_shifts_px,
    eval_normal_3d, eval_snell_shift_px, eval_surface_profile, popover_safe_arrow_offset,
    refract_3d, smootherstep_with_deriv, trace_cross_section_17_rays,
};
pub use physics::{
    AutoFlickSequence, AutoJellyTossSequence, DualSpringOscilloscope,
    FREE_LENS_ANCHOR_ORB_CENTER_DIP, FREE_LENS_ANCHOR_ORB_RADIUS_DIP, FREE_LENS_ROAM_LIMIT_DIP,
    FreeLensJelly2D, OSCILLOSCOPE_CAPACITY, OSCILLOSCOPE_HZ, OSCILLOSCOPE_WINDOW_SECS,
    OpticalSpring1D, OscilloscopeSample, REDUCE_MOTION_SNAP_SECS, SPRING_SETTLE_POS_EPS,
    SPRING_SETTLE_VEL_EPS, rubber_band_asymptotic,
};
pub use spec::{
    ComponentTuningSpec, LabBackdropKind, LabParamId, LabSpecimenKind, LiquidGlassUniforms,
    OpticalTuning, PhysicsTuning, PopoverArrowAlign, PopoverArrowSide, ShaderDebugView,
    SurfaceProfile, optical_to_uniforms, resolve_component_tuning,
};

#[cfg(test)]
mod tests;
