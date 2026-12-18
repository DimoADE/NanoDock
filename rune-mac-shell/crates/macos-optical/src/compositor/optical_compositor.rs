use std::sync::{Arc, Mutex};

use rune::compose::{Compositor, DeviceKey, Frame};

use super::device_cache::shared_cache_for_compositor;
use super::pass::OpticalPass;
use crate::dxbc::DeviceId;
use crate::spec::{MARK_LIQUID_GLASS, is_optical_effect_mark, lookup_liquid_glass};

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
    lens_surface: Option<rune::NativeSurface>,
    lens_revision: u64,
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
            lens_surface: None,
            lens_revision: 0,
            lens_backdrop_tint: None,
            last_lens_tint: [0.0; 4],
        }
    }

    /// Supply an independently updated, client-sized BGRA desktop image for clear lip lenses.
    pub fn with_lens_surface(mut self, surface: rune::NativeSurface) -> Self {
        self.lens_surface = Some(surface);
        self
    }

    /// Supply a shared darkening tint applied onto untinted desktop-lens cards when WGC capture
    /// bypasses a click-through mist surface behind the window.
    pub fn with_lens_backdrop_tint(mut self, tint: LensBackdropTint) -> Self {
        self.lens_backdrop_tint = Some(tint);
        self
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

        if self.device_key != Some(f.device_key()) || self.pass.is_none() {
            let cache = shared_cache_for_compositor(f.device);
            self.device_key = Some(f.device_key());
            self.device_id = DeviceId::of(f.device);
            self.pass = Some(OpticalPass::new(f.device, cache));
        }
        let Some(pass) = &mut self.pass else {
            f.draw_ui();
            return;
        };

        if let Some(surface) = &self.lens_surface {
            pass.lens_blur_ready &= !lens_changed;
            let current = f.surface_texture(surface).ok().flatten();
            if let Some(frame) = current.filter(|frame| frame.size() == [f.size.0, f.size.1]) {
                if pass.lens_source.as_ref().is_none_or(|view| view.texture() != frame.texture()) {
                    pass.lens_blur_ready = false;
                    pass.lens_source = Some(frame.texture().create_view(&Default::default()));
                }
            } else {
                pass.lens_source = None;
            }
        }
        pass.lens_backdrop_tint = lens_tint;
        // Desktop lenses read the external `lens_source`, not Rune's in-window backdrop copy.
        // Clear their backdrop request while a live `lens_source` is bound so Rune keeps them
        // inside the open render pass (no full-target `copy_texture_to_texture`, partial frames
        // still redraw in place), and restore it when `lens_source` is cleared without a UI rebuild.
        let has_lens = pass.lens_source.is_some();
        for instance in &mut f.rt.instances {
            if instance.effect_mark() != Some(MARK_LIQUID_GLASS) {
                continue;
            }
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
            && let (Some(lens_view), Some(pyramid)) = (pass.lens_source.as_ref(), pass.pyramid.as_mut())
        {
            pyramid.encode_for(f.device, f.encoder, lens_view, key);
            pass.lens_blur_ready = true;
        }
        if !icons_changed && !lens_changed && !tint_changed {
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
    }

    fn on_rest(&mut self, _all: bool) {
        // Drop the blur pyramid's GPU textures while resting/hidden; `prepare_sites` recreates
        // them lazily on the next frame that has a frosted slot.
        if let Some(pass) = &mut self.pass {
            pass.release_pyramid();
        }
    }
}
