//! Shared optical compositor telemetry bridge for GPU quality tier detection, one-shot startup
//! GPU diagnostics, desktop-lens frame liveness tracking, and fixed blur-pyramid envelope caching.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, Once};

use macos_optical::{OpticalCompositor, OpticalQualityTier, detect_quality_tier};
use rune::compose::{Compositor, Frame};

const TIER_FULL: u8 = 1;
const TIER_IGPU: u8 = 2;

static GPU_PROFILE_LOGGED: Once = Once::new();

#[inline]
const fn encode_tier(tier: OpticalQualityTier) -> u8 {
    match tier {
        OpticalQualityTier::Full => TIER_FULL,
        OpticalQualityTier::IntegratedGpu => TIER_IGPU,
    }
}

#[inline]
const fn decode_tier(raw: u8) -> Option<OpticalQualityTier> {
    match raw {
        TIER_FULL => Some(OpticalQualityTier::Full),
        TIER_IGPU => Some(OpticalQualityTier::IntegratedGpu),
        _ => None,
    }
}

/// Records the detected [`OpticalQualityTier`] globally and logs the startup GPU/backdrop profile
/// once to stderr.
pub(crate) fn record_gpu_profile_once(device: &rune::wgpu::Device, tier: OpticalQualityTier) {
    let is_igpu = matches!(tier, OpticalQualityTier::IntegratedGpu);
    crate::state::record_detected_low_cost_igpu(is_igpu);
    GPU_PROFILE_LOGGED.call_once(|| {
        let info = device.adapter_info();
        let host_backdrop_supported = shell_compositor::is_host_backdrop_supported();
        eprintln!(
            "[shell-app] gpu_profile: adapter=\"{}\" device_type={:?} optical_tier={:?} host_backdrop_supported={}",
            info.name, info.device_type, tier, host_backdrop_supported
        );
    });
}

/// Lock-free / lightweight handle synchronizing runtime optical state between a window's
/// [`TrackedOpticalCompositor`] and its Win32 compositor controller.
#[derive(Clone, Default)]
pub(crate) struct OpticalBridgeHandle {
    quality_tier: Arc<AtomicU8>,
    live_lens_frame: Arc<AtomicBool>,
    lens_cache_footprint: Arc<Mutex<Option<[f32; 4]>>>,
}

#[allow(dead_code)]
impl OpticalBridgeHandle {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub(crate) fn quality_tier(&self) -> Option<OpticalQualityTier> {
        decode_tier(self.quality_tier.load(Ordering::Acquire))
    }

    #[inline]
    pub(crate) fn is_low_cost_igpu(&self) -> bool {
        matches!(self.quality_tier(), Some(OpticalQualityTier::IntegratedGpu))
            || crate::state::detected_low_cost_igpu().unwrap_or(false)
    }

    #[inline]
    pub(crate) fn has_live_lens_frame(&self) -> bool {
        self.live_lens_frame.load(Ordering::Acquire)
    }

    pub(crate) fn set_lens_cache_footprint(&self, rect_px: Option<[f32; 4]>) {
        if let Ok(mut slot) = self.lens_cache_footprint.lock() {
            *slot = rect_px;
        }
    }

    #[cfg(test)]
    pub(crate) fn set_live_lens_frame_for_test(&self, live: bool) {
        self.live_lens_frame.store(live, Ordering::Release);
    }

    #[inline]
    fn store_tier(&self, tier: OpticalQualityTier) {
        self.quality_tier.store(encode_tier(tier), Ordering::Release);
    }

    #[inline]
    fn load_footprint(&self) -> Option<[f32; 4]> {
        self.lens_cache_footprint.lock().ok().and_then(|g| *g)
    }
}

/// Thin [`rune::compose::Compositor`] wrapper delegating directly to [`OpticalCompositor`] while
/// publishing GPU quality tier, one-shot GPU diagnostics, desktop-lens liveness, and fixed blur
/// cache envelopes via [`OpticalBridgeHandle`].
pub(crate) struct TrackedOpticalCompositor {
    inner: OpticalCompositor,
    bridge: OpticalBridgeHandle,
}

impl TrackedOpticalCompositor {
    pub(crate) fn new(inner: OpticalCompositor, bridge: OpticalBridgeHandle) -> Self {
        Self { inner, bridge }
    }
}

impl<S: 'static> Compositor<S> for TrackedOpticalCompositor {
    fn animating(&self) -> bool {
        <OpticalCompositor as Compositor<S>>::animating(&self.inner)
    }

    fn draws_own(&self) -> bool {
        <OpticalCompositor as Compositor<S>>::draws_own(&self.inner)
    }

    fn partial_frames(&self) -> bool {
        <OpticalCompositor as Compositor<S>>::partial_frames(&self.inner)
    }

    fn render(&mut self, f: &mut Frame<'_, S>) {
        let tier = self
            .inner
            .quality_tier()
            .unwrap_or_else(|| detect_quality_tier(f.device));
        record_gpu_profile_once(f.device, tier);
        self.bridge.store_tier(tier);
        self.inner
            .set_lens_cache_footprint(self.bridge.load_footprint());

        <OpticalCompositor as Compositor<S>>::render(&mut self.inner, f);

        self.bridge
            .live_lens_frame
            .store(self.inner.has_live_lens_frame(), Ordering::Release);
        if let Some(actual_tier) = self.inner.quality_tier() {
            self.bridge.store_tier(actual_tier);
        }
    }

    fn release_gpu(&mut self) {
        <OpticalCompositor as Compositor<S>>::release_gpu(&mut self.inner);
        self.bridge.live_lens_frame.store(false, Ordering::Release);
    }

    fn on_rest(&mut self, all: bool) {
        <OpticalCompositor as Compositor<S>>::on_rest(&mut self.inner, all);
        self.bridge
            .live_lens_frame
            .store(self.inner.has_live_lens_frame(), Ordering::Release);
    }
}

/// Pure predicate deciding whether an overlay's underlying DWM `HostBackdropController` should be
/// hidden because the external `OpticalCompositor` desktop lens is actively supplying Liquid Glass
/// blur/refraction (eliminating DWM D2D1 + Optical pyramid double blur).
#[inline]
pub(crate) const fn should_hide_dock_host_backdrop_for_optical_lens(
    reduce_transparency: bool,
    frosted: bool,
    blur_percent: u32,
    has_live_lens_frame: bool,
) -> bool {
    !reduce_transparency && !frosted && blur_percent > 0 && has_live_lens_frame
}
