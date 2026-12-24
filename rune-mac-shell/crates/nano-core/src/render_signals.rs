//! Lock-free atomic runtime signals shared across NanoDock rendering and animation loops.
//!
//! Zero Win32, zero GPU/wgpu dependencies, and `#![forbid(unsafe_code)]`.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

/// Runtime optical rendering quality level detected for the active GPU adapter.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum OpticalQualityLevel {
    /// Quality level has not been detected or published yet.
    #[default]
    Unknown = 0,
    /// Full optical quality (discrete GPUs): 16-bit float blur pyramid & multi-tap bezel kernels.
    Full = 1,
    /// Bandwidth-conscious tier for integrated, virtual, or software GPUs.
    IntegratedGpu = 2,
}

impl OpticalQualityLevel {
    /// Encodes this quality level into its raw `u8` representation for atomic storage.
    #[inline]
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    /// Decodes a raw `u8` loaded from an atomic into [`OpticalQualityLevel`].
    #[inline]
    pub const fn from_u8(raw: u8) -> Self {
        match raw {
            1 => Self::Full,
            2 => Self::IntegratedGpu,
            _ => Self::Unknown,
        }
    }

    /// Returns `true` once a concrete quality tier (`Full` or `IntegratedGpu`) has been published.
    #[inline]
    pub const fn is_known(self) -> bool {
        !matches!(self, Self::Unknown)
    }

    /// Returns `true` when full optical quality is active.
    #[inline]
    pub const fn is_full(self) -> bool {
        matches!(self, Self::Full)
    }

    /// Returns `true` when the low-cost integrated/software GPU quality tier is active.
    #[inline]
    pub const fn is_low_cost_igpu(self) -> bool {
        matches!(self, Self::IntegratedGpu)
    }
}

/// Empty animation mask (no active animation slots).
pub const ANIM_SLOT_NONE: u32 = 0;
/// Bitmask slot for the bottom/side Dock magnification, reveal, or bounce animations.
pub const ANIM_SLOT_DOCK: u32 = 1 << 0;
/// Bitmask slot for NanoIsland morph, expand/collapse, or liquid-bridge animations.
pub const ANIM_SLOT_ISLAND: u32 = 1 << 1;
/// Bitmask slot for Control Center / Notification Center / stack popover animations.
pub const ANIM_SLOT_POPOVER: u32 = 1 << 2;
/// Bitmask slot for Stage Manager / window switching transitions.
pub const ANIM_SLOT_STAGE: u32 = 1 << 3;
/// Bitmask slot for Apps Launcher / Launchpad transitions.
pub const ANIM_SLOT_LAUNCHER: u32 = 1 << 4;
/// Bitmask slot for GPU Genie minimize/restore funnel animations.
pub const ANIM_SLOT_GENIE: u32 = 1 << 5;
/// Bitmask slot for Radial Quick-Menu transitions.
pub const ANIM_SLOT_RADIAL: u32 = 1 << 6;
/// Bitmask slot for Toast / HUD banner slide-in/fade-out animations.
pub const ANIM_SLOT_TOAST: u32 = 1 << 7;

/// Strongly typed animation slot identifier corresponding to bits in
/// [`RenderRuntimeSignals::animating_mask`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum AnimationSlot {
    Dock = ANIM_SLOT_DOCK,
    Island = ANIM_SLOT_ISLAND,
    Popover = ANIM_SLOT_POPOVER,
    Stage = ANIM_SLOT_STAGE,
    Launcher = ANIM_SLOT_LAUNCHER,
    Genie = ANIM_SLOT_GENIE,
    Radial = ANIM_SLOT_RADIAL,
    Toast = ANIM_SLOT_TOAST,
}

impl AnimationSlot {
    /// Returns the single-bit `u32` mask for this animation slot.
    #[inline]
    pub const fn bit(self) -> u32 {
        self as u32
    }
}

/// Point-in-time snapshot of [`RenderRuntimeSignals`] for diagnostics and telemetry.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RenderSignalsSnapshot {
    pub quality_tier: OpticalQualityLevel,
    pub dock_lens_live: bool,
    pub animating_mask: u32,
}

/// Lock-free atomic container for hot-path render signals shared across compositor, UI, and
/// background worker threads without mutex contention.
#[derive(Debug, Default)]
pub struct RenderRuntimeSignals {
    quality_tier: AtomicU8,
    dock_lens_live: AtomicBool,
    animating_mask: AtomicU32,
}

impl RenderRuntimeSignals {
    /// Creates a new zero-initialized [`RenderRuntimeSignals`] instance (usable in `static` items).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            quality_tier: AtomicU8::new(OpticalQualityLevel::Unknown.as_u8()),
            dock_lens_live: AtomicBool::new(false),
            animating_mask: AtomicU32::new(ANIM_SLOT_NONE),
        }
    }

    /// Reads the published [`OpticalQualityLevel`].
    #[inline]
    #[must_use]
    pub fn quality_tier(&self) -> OpticalQualityLevel {
        OpticalQualityLevel::from_u8(self.quality_tier.load(Ordering::Acquire))
    }

    /// Publishes a new [`OpticalQualityLevel`].
    #[inline]
    pub fn set_quality_tier(&self, tier: OpticalQualityLevel) {
        self.quality_tier.store(tier.as_u8(), Ordering::Release);
    }

    /// Returns `true` when the published quality level is [`OpticalQualityLevel::IntegratedGpu`].
    #[inline]
    #[must_use]
    pub fn is_low_cost_igpu(&self) -> bool {
        self.quality_tier().is_low_cost_igpu()
    }

    /// Reads whether the Dock desktop-lens optical backdrop frame is currently live.
    #[inline]
    #[must_use]
    pub fn dock_lens_live(&self) -> bool {
        self.dock_lens_live.load(Ordering::Acquire)
    }

    /// Updates whether the Dock desktop-lens optical backdrop frame is currently live.
    #[inline]
    pub fn set_dock_lens_live(&self, live: bool) {
        self.dock_lens_live.store(live, Ordering::Release);
    }

    /// Reads the raw active animation slot bitmask.
    #[inline]
    #[must_use]
    pub fn animating_mask(&self) -> u32 {
        self.animating_mask.load(Ordering::Acquire)
    }

    /// Replaces the entire animation slot bitmask atomically.
    #[inline]
    pub fn set_animating_mask(&self, mask: u32) {
        self.animating_mask.store(mask, Ordering::Release);
    }

    /// Returns `true` if any animation slot bit is set.
    #[inline]
    #[must_use]
    pub fn is_any_animating(&self) -> bool {
        self.animating_mask() != ANIM_SLOT_NONE
    }

    /// Returns `true` if any bit in `mask` is currently active.
    #[inline]
    #[must_use]
    pub fn is_animating(&self, mask: u32) -> bool {
        (self.animating_mask() & mask) != 0
    }

    /// Returns `true` if `slot` is currently marked animating.
    #[inline]
    #[must_use]
    pub fn is_slot_animating(&self, slot: AnimationSlot) -> bool {
        self.is_animating(slot.bit())
    }

    /// Sets all bits in `mask` atomically and returns the previous mask.
    #[inline]
    pub fn set_animating_bits(&self, mask: u32) -> u32 {
        self.animating_mask.fetch_or(mask, Ordering::AcqRel)
    }

    /// Clears all bits in `mask` atomically and returns the previous mask.
    #[inline]
    pub fn clear_animating_bits(&self, mask: u32) -> u32 {
        self.animating_mask.fetch_and(!mask, Ordering::AcqRel)
    }

    /// Marks `slot` as animating (`active = true`) or idle (`active = false`).
    #[inline]
    pub fn set_slot_animating(&self, slot: AnimationSlot, active: bool) {
        if active {
            self.set_animating_bits(slot.bit());
        } else {
            self.clear_animating_bits(slot.bit());
        }
    }

    /// Clears all active animation bits.
    #[inline]
    pub fn clear_all_animating(&self) {
        self.animating_mask.store(ANIM_SLOT_NONE, Ordering::Release);
    }

    /// Resets all runtime signals back to their initial defaults.
    pub fn reset(&self) {
        self.set_quality_tier(OpticalQualityLevel::Unknown);
        self.set_dock_lens_live(false);
        self.clear_all_animating();
    }

    /// Captures a snapshot of all current atomic signal values.
    #[must_use]
    pub fn snapshot(&self) -> RenderSignalsSnapshot {
        RenderSignalsSnapshot {
            quality_tier: self.quality_tier(),
            dock_lens_live: self.dock_lens_live(),
            animating_mask: self.animating_mask(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::thread;

    use super::*;

    #[test]
    fn quality_level_roundtrip_and_predicates() {
        assert_eq!(OpticalQualityLevel::default(), OpticalQualityLevel::Unknown);
        assert!(!OpticalQualityLevel::Unknown.is_known());
        assert!(!OpticalQualityLevel::Unknown.is_full());
        assert!(!OpticalQualityLevel::Unknown.is_low_cost_igpu());

        assert_eq!(OpticalQualityLevel::from_u8(0), OpticalQualityLevel::Unknown);
        assert_eq!(OpticalQualityLevel::from_u8(1), OpticalQualityLevel::Full);
        assert_eq!(
            OpticalQualityLevel::from_u8(2),
            OpticalQualityLevel::IntegratedGpu
        );
        assert_eq!(OpticalQualityLevel::from_u8(99), OpticalQualityLevel::Unknown);

        assert!(OpticalQualityLevel::Full.is_known());
        assert!(OpticalQualityLevel::Full.is_full());
        assert!(!OpticalQualityLevel::Full.is_low_cost_igpu());

        assert!(OpticalQualityLevel::IntegratedGpu.is_known());
        assert!(!OpticalQualityLevel::IntegratedGpu.is_full());
        assert!(OpticalQualityLevel::IntegratedGpu.is_low_cost_igpu());
    }

    #[test]
    fn signals_read_write_slots_and_reset() {
        static GLOBAL_SIGNALS: RenderRuntimeSignals = RenderRuntimeSignals::new();
        assert_eq!(GLOBAL_SIGNALS.quality_tier(), OpticalQualityLevel::Unknown);

        let sig = RenderRuntimeSignals::new();
        assert_eq!(sig.quality_tier(), OpticalQualityLevel::Unknown);
        assert!(!sig.dock_lens_live());
        assert!(!sig.is_any_animating());
        assert_eq!(sig.animating_mask(), ANIM_SLOT_NONE);

        sig.set_quality_tier(OpticalQualityLevel::IntegratedGpu);
        assert_eq!(sig.quality_tier(), OpticalQualityLevel::IntegratedGpu);
        assert!(sig.is_low_cost_igpu());

        sig.set_dock_lens_live(true);
        assert!(sig.dock_lens_live());

        sig.set_slot_animating(AnimationSlot::Dock, true);
        sig.set_slot_animating(AnimationSlot::Island, true);
        sig.set_slot_animating(AnimationSlot::Popover, true);
        sig.set_slot_animating(AnimationSlot::Stage, true);
        assert!(sig.is_any_animating());
        assert!(sig.is_slot_animating(AnimationSlot::Dock));
        assert!(sig.is_slot_animating(AnimationSlot::Island));
        assert!(sig.is_slot_animating(AnimationSlot::Popover));
        assert!(sig.is_slot_animating(AnimationSlot::Stage));
        assert!(!sig.is_slot_animating(AnimationSlot::Genie));
        assert_eq!(
            sig.animating_mask(),
            ANIM_SLOT_DOCK | ANIM_SLOT_ISLAND | ANIM_SLOT_POPOVER | ANIM_SLOT_STAGE
        );

        let snap = sig.snapshot();
        assert_eq!(
            snap,
            RenderSignalsSnapshot {
                quality_tier: OpticalQualityLevel::IntegratedGpu,
                dock_lens_live: true,
                animating_mask: ANIM_SLOT_DOCK
                    | ANIM_SLOT_ISLAND
                    | ANIM_SLOT_POPOVER
                    | ANIM_SLOT_STAGE,
            }
        );

        sig.set_slot_animating(AnimationSlot::Island, false);
        assert!(!sig.is_slot_animating(AnimationSlot::Island));
        assert!(sig.is_slot_animating(AnimationSlot::Dock));

        sig.clear_animating_bits(ANIM_SLOT_DOCK | ANIM_SLOT_POPOVER);
        assert_eq!(sig.animating_mask(), ANIM_SLOT_STAGE);

        sig.reset();
        assert_eq!(sig.snapshot(), RenderSignalsSnapshot::default());
    }

    #[test]
    fn concurrent_slot_updates_are_lossless() {
        let sig = Arc::new(RenderRuntimeSignals::new());
        let slots = [
            AnimationSlot::Dock,
            AnimationSlot::Island,
            AnimationSlot::Popover,
            AnimationSlot::Stage,
            AnimationSlot::Launcher,
            AnimationSlot::Genie,
            AnimationSlot::Radial,
            AnimationSlot::Toast,
        ];
        let handles: Vec<_> = slots
            .into_iter()
            .map(|slot| {
                let s = Arc::clone(&sig);
                thread::spawn(move || {
                    for _ in 0..200 {
                        s.set_slot_animating(slot, true);
                        s.set_slot_animating(slot, false);
                    }
                    s.set_slot_animating(slot, true);
                })
            })
            .collect();
        for h in handles {
            h.join().expect("worker thread join");
        }
        for slot in slots {
            assert!(sig.is_slot_animating(slot), "slot {slot:?} lost");
        }
        sig.clear_all_animating();
        assert!(!sig.is_any_animating());
    }
}
