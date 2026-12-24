use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use rune::compose::{Compositor, DeviceKey, Frame};

use super::device_cache::shared_cache_for_compositor;
use super::pass::OpticalPass;
use crate::dxbc::DeviceId;
use crate::quality::{OpticalQualityTier, detect_quality_tier};
use crate::spec::{
    MARK_LIQUID_BRIDGE, MARK_LIQUID_GLASS, is_optical_effect_mark, lookup_liquid_bridge,
    lookup_liquid_glass,
};

/// Window-relative physical pixel sub-rectangle captured into an external `lens_source` texture.
///
/// When `origin_px == [0, 0]` and `size_px == [window_w, window_h]`, the texture spans the full
/// window viewport; when cropped (e.g. Desktop Widgets card union + blur halo), `OpticalCompositor`
/// shifts desktop-lens uniforms by `-origin_px` and binds `size_px` so refraction and blur sample
/// exact window-aligned texels from the smaller texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LensSubrectPx {
    pub origin_px: [i32; 2],
    pub size_px: [u32; 2],
}

static HWND_LENS_SUBRECTS: OnceLock<Mutex<HashMap<isize, LensSubrectPx>>> = OnceLock::new();

/// Registers (or clears when `None`) the window-relative physical pixel sub-rectangle captured
/// into `hwnd`'s external `lens_source` texture.
pub fn set_hwnd_lens_subrect_px(hwnd: isize, subrect: Option<LensSubrectPx>) {
    if hwnd == 0 {
        return;
    }
    let map = HWND_LENS_SUBRECTS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
    match subrect {
        Some(rect) if rect.size_px[0] > 0 && rect.size_px[1] > 0 => {
            guard.insert(hwnd, rect);
        }
        _ => {
            guard.remove(&hwnd);
        }
    }
}

/// Reads the registered `lens_source` sub-rectangle for `hwnd`, if any.
pub fn hwnd_lens_subrect_px(hwnd: isize) -> Option<LensSubrectPx> {
    if hwnd == 0 {
        return None;
    }
    let map = std::sync::OnceLock::get(&HWND_LENS_SUBRECTS)?;
    map.lock().unwrap_or_else(|e| e.into_inner()).get(&hwnd).copied()
}

/// Resolves which window-relative sub-rectangle an imported `lens_source` texture covers.
///
/// Matches a registered sub-rect when its dimensions equal `frame_size`, falls back to full-window
/// `[0, 0]` when `frame_size == [window_size.0, window_size.1]`, and returns `None` otherwise so
/// stale or mismatched-size frames are never sampled misaligned.
pub(crate) fn resolve_lens_frame_subrect(
    frame_size: [u32; 2],
    window_size: (u32, u32),
    registered: Option<LensSubrectPx>,
) -> Option<LensSubrectPx> {
    if frame_size[0] == 0 || frame_size[1] == 0 {
        return None;
    }
    if let Some(reg) = registered
        && reg.size_px == frame_size
    {
        return Some(reg);
    }
    if frame_size == [window_size.0, window_size.1] {
        return Some(LensSubrectPx {
            origin_px: [0, 0],
            size_px: frame_size,
        });
    }
    None
}

/// Whether `spec` renders a desktop lens from the external `lens_source` capture rather than the
/// window's own rendered backdrop (mirrors `OpticalPass::prepare_pyramids`).
fn is_desktop_lens(spec: &crate::spec::LiquidGlassSpec) -> bool {
    spec.lip_bezel
        && spec.frost_radius > 0.0
        && !spec.reduce_transparency
        && spec.physical.is_some()
}

/// Shared sRGB `[r, g, b, alpha]` darkening tint applied onto untinted desktop-lens glass cards
/// when per-window WGC capture bypasses a separate click-through mist backdrop behind the window.
#[derive(Clone, Debug, Default)]
pub struct LensBackdropTint(Arc<Mutex<[f32; 4]>>);

impl LensBackdropTint {
    /// Creates a cleared (`alpha = 0`) tint slot.
    pub fn new() -> Self {
        Self(Arc::new(Mutex::new([0.0; 4])))
    }

    /// Creates a tint slot pre-initialized with `rgba`.
    pub fn with_rgba(rgba: [f32; 4]) -> Self {
        Self(Arc::new(Mutex::new(rgba)))
    }

    /// Updates the active sRGB `[r, g, b, alpha]` tint (`alpha <= 0` disables tinting).
    pub fn set(&self, rgba: [f32; 4]) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = rgba;
    }

    /// Reads the current sRGB `[r, g, b, alpha]` tint.
    pub fn rgba(&self) -> [f32; 4] {
        *self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Compositor rendering macOS 27 optical `El::effect` slots (`LiquidGlass`, `ProgressiveBlur`,
/// `VibrantBlend`, `ConicWheel`) atop any Rune window or overlay.
pub struct OpticalCompositor {
    device_key: Option<DeviceKey>,
    device_id: Option<DeviceId>,
    pass: Option<OpticalPass>,
    quality_tier: Option<OpticalQualityTier>,
    explicit_quality_tier: bool,
    lens_cache_footprint: Option<[f32; 4]>,
    lens_surface: Option<rune::NativeSurface>,
    lens_revision: u64,
    lens_subrect: Option<LensSubrectPx>,
    lens_backdrop_tint: Option<LensBackdropTint>,
    last_lens_tint: [f32; 4],
}

impl Default for OpticalCompositor {
    fn default() -> Self {
        Self::new()
    }
}

impl OpticalCompositor {
    /// Creates a new `OpticalCompositor` ready to attach via `App::compositor`.
    pub fn new() -> Self {
        Self {
            device_key: None,
            device_id: None,
            pass: None,
            quality_tier: None,
            explicit_quality_tier: false,
            lens_cache_footprint: None,
            lens_surface: None,
            lens_revision: 0,
            lens_subrect: None,
            lens_backdrop_tint: None,
            last_lens_tint: [0.0; 4],
        }
    }

    /// Overrides the active [`OpticalQualityTier`] (`None` restores automatic per-device detection
    /// on the next frame).
    pub fn set_quality_tier(&mut self, tier: Option<OpticalQualityTier>) {
        self.quality_tier = tier;
        self.explicit_quality_tier = tier.is_some();
        if let (Some(t), Some(pass)) = (tier, self.pass.as_mut()) {
            pass.set_quality_tier(t);
        }
    }

    /// Returns the currently configured or auto-detected [`OpticalQualityTier`], if known.
    pub fn quality_tier(&self) -> Option<OpticalQualityTier> {
        self.quality_tier
    }

    /// Returns `true` when an external desktop `lens_source` texture was validly bound for the
    /// latest rendered frame.
    pub fn has_live_lens_frame(&self) -> bool {
        self.pass
            .as_ref()
            .is_some_and(|pass| pass.lens_source.is_some())
    }

    /// Configures a fixed physical-pixel bounding envelope `[x, y, w, h]` used to cache the
    /// desktop-lens blur pyramid across hover/magnification animations (such as Dock zoom).
    pub fn set_lens_cache_footprint(&mut self, rect_px: Option<[f32; 4]>) {
        let valid = rect_px.filter(|r| {
            r.iter().all(|v| v.is_finite()) && r[2] > 0.0 && r[3] > 0.0
        });
        self.lens_cache_footprint = valid;
        if let Some(pass) = self.pass.as_mut() {
            pass.set_lens_cache_footprint(valid);
        }
    }

    /// Supply an independently updated BGRA desktop image for clear lip lenses.
    pub fn with_lens_surface(mut self, surface: rune::NativeSurface) -> Self {
        self.lens_surface = Some(surface);
        self
    }

    /// Supply an explicit window-relative sub-rectangle for `lens_surface` (overrides any
    /// per-HWND registration; useful for direct callers and offscreen tests).
    pub fn with_lens_subrect_px(mut self, subrect: LensSubrectPx) -> Self {
        self.lens_subrect = Some(subrect);
        self
    }

    /// Updates or clears the explicit `lens_surface` sub-rectangle override.
    pub fn set_lens_subrect_px(&mut self, subrect: Option<LensSubrectPx>) {
        self.lens_subrect = subrect;
    }

    /// Supply a shared darkening tint applied onto untinted desktop-lens cards when WGC capture
    /// bypasses a click-through mist surface behind the window.
    pub fn with_lens_backdrop_tint(mut self, tint: LensBackdropTint) -> Self {
        self.lens_backdrop_tint = Some(tint);
        self
    }

    /// Imports the external `lens_surface` (when attached) and synchronizes its window-relative
    /// sub-rectangle on `pass`. Returns `true` when the bound sub-rectangle changed this frame.
    fn sync_lens_source<S: 'static>(
        lens_surface: Option<&rune::NativeSurface>,
        explicit_subrect: Option<LensSubrectPx>,
        pass: &mut OpticalPass,
        f: &mut Frame<'_, S>,
        lens_changed: bool,
    ) -> bool {
        let Some(surface) = lens_surface else {
            return false;
        };
        let prev_subrect = (pass.lens_origin_px, pass.lens_size_px);
        pass.lens_blur_ready &= !lens_changed;
        let registered = explicit_subrect.or_else(|| {
            #[cfg(target_os = "windows")]
            {
                f.native_hwnd().and_then(hwnd_lens_subrect_px)
            }
            #[cfg(not(target_os = "windows"))]
            {
                None
            }
        });
        let current = f.surface_texture(surface).ok().flatten();
        if let Some((frame, sub)) = current.and_then(|frame| {
            resolve_lens_frame_subrect(frame.size(), f.size, registered).map(|sub| (frame, sub))
        }) {
            let tex_changed = pass
                .lens_source
                .as_ref()
                .is_none_or(|view| view.texture() != frame.texture());
            let rect_changed =
                pass.lens_origin_px != sub.origin_px || pass.lens_size_px != sub.size_px;
            if tex_changed || rect_changed {
                pass.lens_blur_ready = false;
            }
            if tex_changed {
                pass.lens_source = Some(frame.texture().create_view(&Default::default()));
            }
            pass.lens_origin_px = sub.origin_px;
            pass.lens_size_px = sub.size_px;
        } else {
            pass.lens_source = None;
            pass.lens_origin_px = [0, 0];
            pass.lens_size_px = [0, 0];
        }
        (pass.lens_origin_px, pass.lens_size_px) != prev_subrect
    }

    /// Records the device identity a compositor would have picked up in `render`, for tests that
    /// exercise `release_gpu` without driving a full frame.
    #[cfg(test)]
    pub(crate) fn attach_device_for_test(&mut self, device: &rune::wgpu::Device) {
        self.device_id = DeviceId::of(device);
    }
}

impl<S: 'static> Compositor<S> for OpticalCompositor {
    fn animating(&self) -> bool {
        let lens_dirty = self
            .lens_surface
            .as_ref()
            .is_some_and(|s| s.revision() != self.lens_revision);
        let tint_dirty = self
            .lens_backdrop_tint
            .as_ref()
            .is_some_and(|t| t.rgba() != self.last_lens_tint);
        lens_dirty || tint_dirty
    }

    fn draws_own(&self) -> bool {
        false
    }

    fn partial_frames(&self) -> bool {
        true
    }

    fn render(&mut self, f: &mut Frame<'_, S>) {
        let revision = self.lens_surface.as_ref().map_or(0, rune::NativeSurface::revision);
        let lens_changed = revision != self.lens_revision;
        self.lens_revision = revision;
        let lens_tint = self
            .lens_backdrop_tint
            .as_ref()
            .map_or([0.0; 4], LensBackdropTint::rgba);
        let tint_changed = lens_tint != self.last_lens_tint;
        self.last_lens_tint = lens_tint;
        let has_optical = f
            .rt
            .effect_slots()
            .any(|slot| is_optical_effect_mark(slot.mark));
        if !has_optical {
            if let Some(pass) = &mut self.pass {
                pass.clear_frame_refs();
                pass.note_pyramid_idle();
            }
            f.effects_unchanged();
            f.draw_ui();
            return;
        }

        let active_tier = if self.explicit_quality_tier {
            self.quality_tier
                .unwrap_or_else(|| detect_quality_tier(f.device))
        } else {
            *self
                .quality_tier
                .get_or_insert_with(|| detect_quality_tier(f.device))
        };

        if self.device_key != Some(f.device_key()) || self.pass.is_none() {
            let cache = shared_cache_for_compositor(f.device);
            self.device_key = Some(f.device_key());
            self.device_id = DeviceId::of(f.device);
            let mut pass = OpticalPass::new_with_tier(f.device, cache, active_tier);
            pass.set_lens_cache_footprint(self.lens_cache_footprint);
            self.pass = Some(pass);
        }
        let Some(pass) = &mut self.pass else {
            f.draw_ui();
            return;
        };
        pass.set_quality_tier(active_tier);
        pass.set_lens_cache_footprint(self.lens_cache_footprint);

        let subrect_changed = Self::sync_lens_source(
            self.lens_surface.as_ref(),
            self.lens_subrect,
            pass,
            f,
            lens_changed,
        );
        pass.lens_backdrop_tint = lens_tint;
        // Desktop lenses read the external `lens_source`, not Rune's in-window backdrop copy.
        // Clear their backdrop request while a live `lens_source` is bound so Rune keeps them
        // inside the open render pass (no full-target `copy_texture_to_texture`, partial frames
        // still redraw in place), and restore it when `lens_source` is cleared without a UI rebuild.
        let has_lens = pass.lens_source.is_some();
        for instance in &mut f.rt.instances {
            match instance.effect_mark() {
                Some(MARK_LIQUID_GLASS) => {
                    let handle = instance.uv[0].to_bits();
                    if let Some(spec) = lookup_liquid_glass(handle)
                        && is_desktop_lens(&spec)
                    {
                        instance.params[0] = if has_lens || !spec.needs_backdrop() {
                            0.0
                        } else {
                            1.0
                        };
                    }
                }
                Some(MARK_LIQUID_BRIDGE) => {
                    let handle = instance.uv[0].to_bits();
                    if let Some(spec) = lookup_liquid_bridge(handle)
                        && spec.needs_backdrop()
                    {
                        instance.params[0] = if has_lens { 0.0 } else { 1.0 };
                    }
                }
                _ => {}
            }
        }
        let clear = f.rt.clear_color();
        f.ui.set_fade_stops(f.rt.fade_stops());
        f.ui.prepare(
            f.device,
            f.queue,
            &mut f.rt.text.atlas,
            &f.rt.instances,
            f.size,
        );
        let sites = f.ui.effect_sites();
        let icons_changed = pass.prepare_sites(f.device, f.queue, &sites, f.size);
        if let Some(key) = pass.lens_pyramid
            && !pass.lens_blur_ready
            && let (Some(lens_view), Some(pyramid)) = (
                pass.lens_source.as_ref(),
                pass.lens_pyramid_pass.as_mut(),
            )
        {
            pyramid.encode_for(f.device, f.encoder, lens_view, key);
            pass.lens_blur_ready = true;
        }
        if !icons_changed && !lens_changed && !tint_changed && !subrect_changed {
            f.effects_unchanged();
        }
        let device = f.device;
        f.ui.draw_with_backdrop(f.encoder, f.target, clear, &mut |phase, site| {
            pass.handle_phase(device, phase, site);
        });
        pass.end_frame();
    }

    fn release_gpu(&mut self) {
        // Only drop this compositor's instance-local GPU state. The process-wide
        // `SharedOpticalCache` (DX12 PSOs, mipmap icon uploads) is shared by every compositor on
        // the same device (Dock, MenuBar, other overlays): evicting it here would force a full
        // PSO rebuild and icon re-upload the next time any overlay opens. The registry holds a
        // `Weak` to the cache, so it auto-evicts once the last `Arc` (last live compositor or
        // offscreen/prewarm holder) drops, and explicit device-loss/shutdown paths call
        // `evict_device_cache`.
        self.pass = None;
        self.device_key = None;
        self.device_id = None;
        if !self.explicit_quality_tier {
            self.quality_tier = None;
        }
    }

    fn on_rest(&mut self, _all: bool) {
        // Drop the blur pyramid's GPU textures while resting/hidden; `prepare_sites` recreates
        // them lazily on the next frame that has a frosted slot.
        if let Some(pass) = &mut self.pass {
            pass.release_pyramid();
        }
    }
}
