//! Offscreen 3D preview runtime integrating `macos-optical` quality tiers and cache eviction
//! with [`nano_core::RenderRuntimeSignals`] and TDR device-lost broadcast handling.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use macos_optical::{
    OPTICAL_FLAG_LOW_COST_IGPU, OpticalQualityTier, detect_quality_tier, evict_device_cache,
};
use nano_core::{OpticalQualityLevel, RenderRuntimeSignals};
use rune::render::Gpu;

/// Default idle duration (seconds) after which [`StagePreviewRuntime`] releases its standalone
/// offscreen `wgpu::Device` and `wgpu::Queue` back to the GPU driver (~25–45 MB).
pub const STAGE_PREVIEW_IDLE_RELEASE_SECS: u64 = 30;

/// Pure decision helper returning `true` when `elapsed` idle time has reached `threshold`.
#[inline]
#[must_use]
pub fn should_release_idle_device(elapsed: Duration, threshold: Duration) -> bool {
    elapsed >= threshold
}

/// Deterministic rendering budget resolved from [`OpticalQualityTier`] for offscreen Stage
/// Manager 3D previews.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StagePreviewQualityBudget {
    pub quality_tier: OpticalQualityTier,
    pub effective_scale: f32,
    pub max_mip_levels: u32,
    pub optical_flags: u32,
}

impl StagePreviewQualityBudget {
    /// Resolves a preview rendering budget for `tier` and a requested display `scale`.
    #[must_use]
    pub fn for_tier(tier: OpticalQualityTier, requested_scale: f32) -> Self {
        let clamped_scale = requested_scale.clamp(0.5, 4.0);
        match tier {
            OpticalQualityTier::Full => Self {
                quality_tier: OpticalQualityTier::Full,
                effective_scale: clamped_scale,
                max_mip_levels: 8,
                optical_flags: 0,
            },
            OpticalQualityTier::IntegratedGpu => Self {
                quality_tier: OpticalQualityTier::IntegratedGpu,
                effective_scale: clamped_scale.min(1.5),
                max_mip_levels: 5,
                optical_flags: OPTICAL_FLAG_LOW_COST_IGPU,
            },
        }
    }

    /// Returns `true` when the lightweight iGPU preview path is active.
    #[inline]
    #[must_use]
    pub const fn is_low_cost_igpu(self) -> bool {
        (self.optical_flags & OPTICAL_FLAG_LOW_COST_IGPU) != 0
    }
}

/// Maps Layer 0 [`OpticalQualityLevel`] onto [`macos_optical::OpticalQualityTier`].
#[inline]
#[must_use]
pub const fn optical_tier_from_level(level: OpticalQualityLevel) -> Option<OpticalQualityTier> {
    match level {
        OpticalQualityLevel::Full => Some(OpticalQualityTier::Full),
        OpticalQualityLevel::IntegratedGpu => Some(OpticalQualityTier::IntegratedGpu),
        OpticalQualityLevel::Unknown => None,
    }
}

/// Maps [`macos_optical::OpticalQualityTier`] onto Layer 0 [`OpticalQualityLevel`].
#[inline]
#[must_use]
pub const fn optical_level_from_tier(tier: OpticalQualityTier) -> OpticalQualityLevel {
    match tier {
        OpticalQualityTier::Full => OpticalQualityLevel::Full,
        OpticalQualityTier::IntegratedGpu => OpticalQualityLevel::IntegratedGpu,
    }
}

struct CachedPreviewDevice {
    device: wgpu::Device,
    queue: wgpu::Queue,
    detected_tier: OpticalQualityTier,
    epoch: u64,
    last_used_at: Instant,
}

/// Thread-safe GPU lifecycle coordinator for Stage Manager's 3D offscreen preview pipeline.
///
/// - Aligns quality tier with [`macos_optical::detect_quality_tier`] and
///   [`nano_core::RenderRuntimeSignals`];
/// - Receives TDR / device-lost broadcasts via [`Self::on_device_lost`], evicting
///   `macos-optical` device caches and dropping stale `wgpu::Device` state so subsequent previews
///   recreate cleanly.
pub struct StagePreviewRuntime {
    signals: Mutex<Option<Arc<RenderRuntimeSignals>>>,
    cached: Mutex<Option<CachedPreviewDevice>>,
    device_lost_epoch: AtomicU64,
    evictions_performed: AtomicU64,
}

impl Default for StagePreviewRuntime {
    fn default() -> Self {
        Self::new(None)
    }
}

impl StagePreviewRuntime {
    /// Creates a new [`StagePreviewRuntime`] optionally bound to shared [`RenderRuntimeSignals`].
    #[must_use]
    pub fn new(signals: Option<Arc<RenderRuntimeSignals>>) -> Self {
        Self {
            signals: Mutex::new(signals),
            cached: Mutex::new(None),
            device_lost_epoch: AtomicU64::new(0),
            evictions_performed: AtomicU64::new(0),
        }
    }

    /// Creates a [`StagePreviewRuntime`] bound to `signals`.
    #[must_use]
    pub fn with_render_signals(signals: Arc<RenderRuntimeSignals>) -> Self {
        Self::new(Some(signals))
    }

    /// Attaches or replaces the shared [`RenderRuntimeSignals`] bus.
    pub fn attach_render_signals(&self, signals: Option<Arc<RenderRuntimeSignals>>) {
        *self.signals.lock().unwrap_or_else(PoisonError::into_inner) = signals;
    }

    /// Returns the attached [`RenderRuntimeSignals`] handle, if any.
    #[must_use]
    pub fn render_signals(&self) -> Option<Arc<RenderRuntimeSignals>> {
        self.signals
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Resolves the effective [`OpticalQualityTier`] from [`RenderRuntimeSignals`] (when known),
    /// falling back to `fallback_tier` without acquiring `self.cached`.
    fn resolve_tier_from_signals(&self, fallback_tier: OpticalQualityTier) -> OpticalQualityTier {
        if let Some(sig) = self.render_signals()
            && let Some(tier) = optical_tier_from_level(sig.quality_tier())
        {
            return tier;
        }
        fallback_tier
    }

    /// Resolves the effective [`OpticalQualityTier`] from [`RenderRuntimeSignals`] (when known),
    /// falling back to the cached adapter's detected tier or [`OpticalQualityTier::Full`].
    #[must_use]
    pub fn effective_quality_tier(&self) -> OpticalQualityTier {
        if let Some(sig) = self.render_signals()
            && let Some(tier) = optical_tier_from_level(sig.quality_tier())
        {
            return tier;
        }
        self.cached
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map_or(OpticalQualityTier::Full, |c| c.detected_tier)
    }

    /// Resolves the preview rendering budget for `requested_scale` using the current quality tier.
    #[must_use]
    pub fn resolve_budget(&self, requested_scale: f32) -> StagePreviewQualityBudget {
        StagePreviewQualityBudget::for_tier(self.effective_quality_tier(), requested_scale)
    }

    /// Detects the [`OpticalQualityTier`] for `device` via `macos-optical` and synchronizes it
    /// with [`RenderRuntimeSignals`] (publishing when `Unknown`, honoring explicit host tier
    /// overrides otherwise).
    pub fn sync_quality_tier_for_device(&self, device: &wgpu::Device) -> OpticalQualityTier {
        let detected = detect_quality_tier(device);
        if let Some(sig) = self.render_signals() {
            if let Some(published) = optical_tier_from_level(sig.quality_tier()) {
                return published;
            }
            sig.set_quality_tier(optical_level_from_tier(detected));
        }
        detected
    }

    /// Handles a TDR / device-lost broadcast by incrementing the recovery epoch, evicting any
    /// cached `wgpu::Device` from `macos-optical`, and forcing lazy recreation on the next render.
    pub fn on_device_lost(&self) -> u64 {
        let next_epoch = self.device_lost_epoch.fetch_add(1, Ordering::AcqRel) + 1;
        let stale = self
            .cached
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(cached) = stale {
            evict_device_cache(&cached.device);
            self.evictions_performed.fetch_add(1, Ordering::AcqRel);
        }
        next_epoch
    }

    /// Current monotonic TDR / device-lost epoch counter.
    #[inline]
    #[must_use]
    pub fn device_lost_epoch(&self) -> u64 {
        self.device_lost_epoch.load(Ordering::Acquire)
    }

    /// Number of cached GPU devices evicted via [`macos_optical::evict_device_cache`] on TDR
    /// or idle/explicit release.
    #[inline]
    #[must_use]
    pub fn evictions_performed(&self) -> u64 {
        self.evictions_performed.load(Ordering::Acquire)
    }

    /// Returns `true` when an offscreen `wgpu::Device` is currently cached.
    #[must_use]
    pub fn has_cached_device(&self) -> bool {
        self.cached
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }

    /// Releases the cached offscreen `wgpu::Device` (and evicts its `macos-optical` device cache)
    /// when it has remained idle for at least `idle_for`.
    ///
    /// Clean idle release does **not** bump [`Self::device_lost_epoch`]; the next
    /// [`Self::acquire_device`] call lazily recreates the device on demand.
    pub fn release_idle_device(&self, idle_for: Duration) -> bool {
        let stale = {
            let mut guard = self.cached.lock().unwrap_or_else(PoisonError::into_inner);
            match guard.as_ref() {
                Some(cached)
                    if should_release_idle_device(cached.last_used_at.elapsed(), idle_for) =>
                {
                    guard.take()
                }
                _ => None,
            }
        };
        if let Some(cached) = stale {
            evict_device_cache(&cached.device);
            self.evictions_performed.fetch_add(1, Ordering::AcqRel);
            return true;
        }
        false
    }

    /// Immediately releases the cached offscreen `wgpu::Device` (and evicts its `macos-optical`
    /// device cache) if present, e.g. when Stage Manager is disabled or shutting down.
    ///
    /// Clean release does **not** bump [`Self::device_lost_epoch`]; subsequent
    /// [`Self::acquire_device`] calls lazily recreate the device on demand.
    pub fn release_device_now(&self) -> bool {
        let stale = self
            .cached
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(cached) = stale {
            evict_device_cache(&cached.device);
            self.evictions_performed.fetch_add(1, Ordering::AcqRel);
            return true;
        }
        false
    }

    /// Acquires a cached or freshly created offscreen `(wgpu::Device, wgpu::Queue, OpticalQualityTier)`
    /// pair aligned with the current TDR epoch and [`RenderRuntimeSignals`].
    pub fn acquire_device(&self) -> Option<(wgpu::Device, wgpu::Queue, OpticalQualityTier)> {
        let epoch = self.device_lost_epoch();
        {
            let mut guard = self.cached.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(cached) = guard.as_mut()
                && cached.epoch == epoch
            {
                cached.last_used_at = Instant::now();
                let device = cached.device.clone();
                let queue = cached.queue.clone();
                let detected_tier = cached.detected_tier;
                drop(guard);
                let tier = self.resolve_tier_from_signals(detected_tier);
                return Some((device, queue, tier));
            }
        }

        let (device, queue) = create_preview_wgpu_device()?;
        let detected_tier = self.sync_quality_tier_for_device(&device);
        {
            let mut guard = self.cached.lock().unwrap_or_else(PoisonError::into_inner);
            let current_epoch = self.device_lost_epoch();
            if current_epoch == epoch {
                *guard = Some(CachedPreviewDevice {
                    device: device.clone(),
                    queue: queue.clone(),
                    detected_tier,
                    epoch: current_epoch,
                    last_used_at: Instant::now(),
                });
            }
        }
        Some((device, queue, self.resolve_tier_from_signals(detected_tier)))
    }
}

fn create_preview_wgpu_device() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = Gpu::instance();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
        apply_limit_buckets: false,
    }))
    .ok()?;
    let adapter_limits = adapter.limits();
    let mut required_limits =
        wgpu::Limits::downlevel_defaults().using_resolution(adapter_limits.clone());
    required_limits.max_non_sampler_bindings = 1_024.min(adapter_limits.max_non_sampler_bindings);

    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("stage-manager-preview"),
        required_features: wgpu::Features::empty(),
        required_limits,
        memory_hints: wgpu::MemoryHints::Manual {
            suballocated_device_memory_block_size: (4 * 1024 * 1024)..(4 * 1024 * 1024),
        },
        trace: wgpu::Trace::Off,
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
    }))
    .ok()
}

/// Process-wide default [`StagePreviewRuntime`] used by free preview helper functions and
/// notified by `T4` D3D11 TDR recovery.
#[must_use]
pub fn global_preview_runtime() -> &'static Arc<StagePreviewRuntime> {
    static GLOBAL: OnceLock<Arc<StagePreviewRuntime>> = OnceLock::new();
    GLOBAL.get_or_init(|| Arc::new(StagePreviewRuntime::default()))
}

/// Broadcasts a TDR / device-lost event to [`global_preview_runtime`], evicting cached
/// `macos-optical` device state and returning the incremented epoch.
#[must_use]
pub fn notify_preview_device_lost() -> u64 {
    global_preview_runtime().on_device_lost()
}

/// Releases [`global_preview_runtime`]'s cached offscreen `wgpu::Device` when it has been idle
/// for at least [`STAGE_PREVIEW_IDLE_RELEASE_SECS`] seconds.
pub fn release_idle_preview_device() -> bool {
    global_preview_runtime()
        .release_idle_device(Duration::from_secs(STAGE_PREVIEW_IDLE_RELEASE_SECS))
}

/// Immediately releases [`global_preview_runtime`]'s cached offscreen `wgpu::Device`, if any
/// (for example when Stage Manager is disabled or shutting down).
pub fn release_preview_device_now() -> bool {
    global_preview_runtime().release_device_now()
}

#[cfg(test)]
mod tests {
    use super::*;

    impl StagePreviewRuntime {
        fn backdate_last_used_at(&self, delta: Duration) -> bool {
            let mut guard = self.cached.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(cached) = guard.as_mut()
                && let Some(backdated) = Instant::now().checked_sub(delta)
            {
                cached.last_used_at = backdated;
                return true;
            }
            false
        }
    }

    #[test]
    fn should_release_idle_device_boundary_cases() {
        let threshold = Duration::from_secs(STAGE_PREVIEW_IDLE_RELEASE_SECS);
        assert_eq!(STAGE_PREVIEW_IDLE_RELEASE_SECS, 30);

        assert!(!should_release_idle_device(Duration::ZERO, threshold));
        assert!(!should_release_idle_device(Duration::from_secs(29), threshold));
        assert!(!should_release_idle_device(
            Duration::from_millis(29_999),
            threshold
        ));
        assert!(should_release_idle_device(Duration::from_secs(30), threshold));
        assert!(should_release_idle_device(Duration::from_secs(31), threshold));
        assert!(should_release_idle_device(Duration::ZERO, Duration::ZERO));
    }

    #[test]
    fn empty_runtime_release_is_noop_and_preserves_epoch() {
        let runtime = StagePreviewRuntime::new(None);
        assert!(!runtime.has_cached_device());
        assert_eq!(runtime.device_lost_epoch(), 0);
        assert_eq!(runtime.evictions_performed(), 0);

        assert!(!runtime.release_idle_device(Duration::ZERO));
        assert!(!runtime.release_idle_device(Duration::from_secs(STAGE_PREVIEW_IDLE_RELEASE_SECS)));
        assert!(!runtime.release_device_now());
        assert_eq!(runtime.device_lost_epoch(), 0);
        assert_eq!(runtime.evictions_performed(), 0);
    }

    #[test]
    fn idle_and_immediate_release_lifecycle_without_bumping_tdr_epoch() {
        let runtime = StagePreviewRuntime::new(None);
        let Some((_dev1, _q1, _tier1)) = runtime.acquire_device() else {
            // Headless environment without a compatible GPU adapter: empty-path test above covers
            // deterministic logic without failing CI on adapterless runners.
            return;
        };

        assert!(runtime.has_cached_device());
        assert_eq!(runtime.device_lost_epoch(), 0);

        // Freshly acquired device must not be evicted before the idle threshold.
        assert!(!runtime.release_idle_device(Duration::from_secs(STAGE_PREVIEW_IDLE_RELEASE_SECS)));
        assert!(runtime.has_cached_device());
        assert_eq!(runtime.device_lost_epoch(), 0);

        // 29s idle is still below the 30s threshold, and a cached `acquire_device` refreshes
        // `last_used_at` back to now.
        if runtime.backdate_last_used_at(Duration::from_secs(29)) {
            assert!(!runtime.release_idle_device(Duration::from_secs(STAGE_PREVIEW_IDLE_RELEASE_SECS)));
            assert!(runtime.has_cached_device());
            assert!(runtime.acquire_device().is_some());
            assert!(!runtime.release_idle_device(Duration::from_secs(10)));
            assert!(runtime.has_cached_device());
        }

        // Releasing once idle threshold is met drops the cached device without bumping TDR epoch.
        let released = if runtime.backdate_last_used_at(Duration::from_secs(31)) {
            runtime.release_idle_device(Duration::from_secs(STAGE_PREVIEW_IDLE_RELEASE_SECS))
        } else {
            runtime.release_idle_device(Duration::ZERO)
        };
        assert!(released);
        assert!(!runtime.has_cached_device());
        assert_eq!(runtime.device_lost_epoch(), 0);
        assert_eq!(runtime.evictions_performed(), 1);

        // Repeated idle/immediate release calls are idempotent no-ops.
        assert!(!runtime.release_idle_device(Duration::ZERO));
        assert!(!runtime.release_device_now());
        assert_eq!(runtime.device_lost_epoch(), 0);

        // Next `acquire_device` seamlessly recreates a fresh device lazily.
        assert!(runtime.acquire_device().is_some());
        assert!(runtime.has_cached_device());
        assert_eq!(runtime.device_lost_epoch(), 0);

        // Immediate release (e.g. Stage Manager disabled) drops it without bumping TDR epoch.
        assert!(runtime.release_device_now());
        assert!(!runtime.has_cached_device());
        assert_eq!(runtime.device_lost_epoch(), 0);
        assert_eq!(runtime.evictions_performed(), 2);
        assert!(!runtime.release_device_now());
    }
}
