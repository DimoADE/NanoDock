use std::collections::{HashMap, HashSet};
use std::mem::size_of;
use std::sync::Arc;

use rune::render::{EffectPhase, EffectSite};
use rune::wgpu;

use super::descriptors::{INITIAL_CAPACITY, SLOT, make_uniform_buffer};
use super::device_cache::SharedOpticalCache;
use crate::pyramid::{LAYER_FORMAT, PyramidPass};
use crate::quality::OpticalQualityTier;
use crate::spec::{
    AnalyticDotUniform, ConicWheelUniform, LiquidBridgeSpec, LiquidBridgeUniform, LiquidGlassSpec,
    LiquidGlassUniform, ProgressiveBlurSpec, ProgressiveBlurUniform, SlotFrameUniform,
    SquircleIconUniform,
};

const ICON_RETAIN_INTERVAL_FRAMES: u64 = 60;

#[derive(Clone, Copy)]
pub(super) enum PreResolvedSpec {
    Unchecked,
    Missing,
    LiquidGlass(usize),
    ProgressiveBlur(usize),
    LiquidBridge(usize),
}

#[derive(Default)]
pub(super) struct PreparedBatch {
    pub(super) frame_uniforms: Vec<SlotFrameUniform>,
    pub(super) lg_uniforms: Vec<LiquidGlassUniform>,
    pub(super) pb_uniforms: Vec<ProgressiveBlurUniform>,
    pub(super) cw_uniforms: Vec<ConicWheelUniform>,
    pub(super) si_uniforms: Vec<SquircleIconUniform>,
    pub(super) ad_uniforms: Vec<AnalyticDotUniform>,
    pub(super) lb_uniforms: Vec<LiquidBridgeUniform>,
    pub(super) lg_formats: Vec<wgpu::TextureFormat>,
    pub(super) pb_formats: Vec<wgpu::TextureFormat>,
    pub(super) cw_formats: Vec<wgpu::TextureFormat>,
    pub(super) si_formats: Vec<wgpu::TextureFormat>,
    pub(super) ad_formats: Vec<wgpu::TextureFormat>,
    pub(super) lb_formats: Vec<wgpu::TextureFormat>,
    pub(super) icons_changed: bool,
}

impl PreparedBatch {
    pub(super) fn clear(&mut self) {
        self.frame_uniforms.clear();
        self.lg_uniforms.clear();
        self.pb_uniforms.clear();
        self.cw_uniforms.clear();
        self.si_uniforms.clear();
        self.ad_uniforms.clear();
        self.lb_uniforms.clear();
        self.lg_formats.clear();
        self.pb_formats.clear();
        self.cw_formats.clear();
        self.si_formats.clear();
        self.ad_formats.clear();
        self.lb_formats.clear();
        self.icons_changed = false;
    }

    #[inline]
    pub(super) fn push_format(formats: &mut Vec<wgpu::TextureFormat>, fmt: wgpu::TextureFormat) {
        if !formats.contains(&fmt) {
            formats.push(fmt);
        }
    }
}

#[derive(Default)]
pub(super) struct UniformStaging {
    staging: Vec<u8>,
    last_uploaded: Vec<u8>,
}

impl UniformStaging {
    pub(super) fn invalidate(&mut self) {
        self.last_uploaded.clear();
    }

    pub(super) fn upload<T: bytemuck::Pod>(
        &mut self,
        queue: &wgpu::Queue,
        buf: Option<&wgpu::Buffer>,
        cap: usize,
        stride: u64,
        items: &[T],
    ) {
        let Some(buf) = buf else { return };
        if items.is_empty() {
            return;
        }
        let count = items.len().min(cap);
        let stride_usize = stride as usize;
        let total = count * stride_usize;
        self.staging.clear();
        self.staging.resize(total, 0);
        for (slot, item) in items.iter().take(count).enumerate() {
            let off = slot * stride_usize;
            self.staging[off..off + size_of::<T>()].copy_from_slice(bytemuck::bytes_of(item));
        }
        if self.staging == self.last_uploaded {
            return;
        }
        queue.write_buffer(buf, 0, &self.staging);
        std::mem::swap(&mut self.staging, &mut self.last_uploaded);
    }
}

#[derive(Clone, Copy)]
pub(super) enum PreparedKind {
    LiquidGlass {
        slot: usize,
        frame_slot: usize,
        needs_backdrop: bool,
        needs_pyramid: bool,
        bleed_px: f32,
    },
    ProgressiveBlur {
        slot: usize,
        frame_slot: usize,
        needs_backdrop: bool,
        needs_pyramid: bool,
        lvl_offset: u32,
    },
    ConicWheel {
        slot: usize,
        frame_slot: usize,
    },
    SquircleIcon {
        slot: usize,
        frame_slot: usize,
        icon_id: u64,
        icon_gen: u64,
    },
    AnalyticDot {
        slot: usize,
        frame_slot: usize,
    },
    LiquidBridge {
        slot: usize,
        frame_slot: usize,
        needs_backdrop: bool,
        needs_pyramid: bool,
        bleed_px: f32,
    },
}

pub(super) type LensPyramidPlan = ([f32; 4], f32, [i32; 2], [u32; 2]);

pub(crate) struct OpticalPass {
    pub(super) cache: Arc<SharedOpticalCache>,
    pub(super) quality_tier: OpticalQualityTier,
    pub(super) lens_cache_footprint: Option<[f32; 4]>,
    pub(super) dummy_tex: wgpu::TextureView,
    pub(super) lens_source: Option<wgpu::TextureView>,
    pub(super) lens_origin_px: [i32; 2],
    pub(super) lens_size_px: [u32; 2],
    pub(super) lens_sites: HashSet<u32>,
    pub(super) lens_pyramid: Option<u32>,
    pub(super) lens_blur_ready: bool,
    pub(super) lens_region: Option<LensPyramidPlan>,
    pub(super) lens_backdrop_tint: [f32; 4],
    pub(super) dummy_level: wgpu::Buffer,
    pub(super) pyramid: Option<PyramidPass>,
    pub(super) lens_pyramid_pass: Option<PyramidPass>,

    pub(super) slot_uniforms: Option<wgpu::Buffer>,
    pub(super) slot_cap: usize,
    pub(super) slot_staging: UniformStaging,

    pub(super) lg_pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
    pub(super) lg_uniforms: Option<wgpu::Buffer>,
    pub(super) lg_cap: usize,
    pub(super) lg_staging: UniformStaging,
    pub(super) lg_binds: Vec<(Option<wgpu::TextureView>, bool, u64, wgpu::BindGroup)>,

    pub(super) pb_pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
    pub(super) pb_uniforms: Option<wgpu::Buffer>,
    pub(super) pb_cap: usize,
    pub(super) pb_staging: UniformStaging,
    pub(super) pb_binds: Vec<(Option<wgpu::TextureView>, u64, wgpu::BindGroup)>,

    pub(super) cw_pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
    pub(super) cw_uniforms: Option<wgpu::Buffer>,
    pub(super) cw_cap: usize,
    pub(super) cw_staging: UniformStaging,
    pub(super) cw_bind: Option<wgpu::BindGroup>,

    pub(super) si_pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
    pub(super) si_uniforms: Option<wgpu::Buffer>,
    pub(super) si_cap: usize,
    pub(super) si_staging: UniformStaging,
    pub(super) si_binds: HashMap<u64, (u64, u64, wgpu::BindGroup)>,

    pub(super) ad_pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
    pub(super) ad_uniforms: Option<wgpu::Buffer>,
    pub(super) ad_cap: usize,
    pub(super) ad_staging: UniformStaging,
    pub(super) ad_bind: Option<wgpu::BindGroup>,

    pub(super) lb_pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
    pub(super) lb_uniforms: Option<wgpu::Buffer>,
    pub(super) lb_cap: usize,
    pub(super) lb_staging: UniformStaging,
    pub(super) lb_binds: Vec<(Option<wgpu::TextureView>, bool, u64, wgpu::BindGroup)>,

    pub(super) uniform_gen: u64,
    pub(super) frame_count: u64,
    pub(super) batch: PreparedBatch,
    pub(super) pyr_requests: Vec<(u32, [f32; 4], f32, bool)>,
    pub(super) resolved_specs: Vec<PreResolvedSpec>,
    pub(super) resolved_lg: Vec<LiquidGlassSpec>,
    pub(super) resolved_pb: Vec<ProgressiveBlurSpec>,
    pub(super) resolved_lb: Vec<LiquidBridgeSpec>,
    pub(super) records: HashMap<u32, PreparedKind>,
    pub(super) seen_backdrops: Vec<wgpu::TextureView>,
    pub(super) icon_views: HashMap<u64, wgpu::TextureView>,
    pub(super) seen_icons: HashSet<u64>,
}

impl OpticalPass {
    #[cfg(test)]
    pub(crate) fn new(device: &wgpu::Device, cache: Arc<SharedOpticalCache>) -> Self {
        Self::new_with_tier(device, cache, OpticalQualityTier::Full)
    }

    pub(crate) fn new_with_tier(
        device: &wgpu::Device,
        cache: Arc<SharedOpticalCache>,
        quality_tier: OpticalQualityTier,
    ) -> Self {
        let dummy_tex = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("optical stand-in"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: LAYER_FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let dummy_level = make_uniform_buffer(device, "optical dummy level", 1, SLOT);

        Self {
            cache,
            quality_tier,
            lens_cache_footprint: None,
            dummy_tex,
            lens_source: None,
            lens_origin_px: [0, 0],
            lens_size_px: [0, 0],
            lens_sites: HashSet::new(),
            lens_pyramid: None,
            lens_blur_ready: false,
            lens_region: None,
            lens_backdrop_tint: [0.0; 4],
            dummy_level,
            pyramid: None,
            lens_pyramid_pass: None,
            slot_uniforms: None,
            slot_cap: 0,
            slot_staging: UniformStaging::default(),
            lg_pipelines: HashMap::new(),
            lg_uniforms: None,
            lg_cap: 0,
            lg_staging: UniformStaging::default(),
            lg_binds: Vec::new(),
            pb_pipelines: HashMap::new(),
            pb_uniforms: None,
            pb_cap: 0,
            pb_staging: UniformStaging::default(),
            pb_binds: Vec::new(),
            cw_pipelines: HashMap::new(),
            cw_uniforms: None,
            cw_cap: 0,
            cw_staging: UniformStaging::default(),
            cw_bind: None,
            si_pipelines: HashMap::new(),
            si_uniforms: None,
            si_cap: 0,
            si_staging: UniformStaging::default(),
            si_binds: HashMap::new(),
            ad_pipelines: HashMap::new(),
            ad_uniforms: None,
            ad_cap: 0,
            ad_staging: UniformStaging::default(),
            ad_bind: None,
            lb_pipelines: HashMap::new(),
            lb_uniforms: None,
            lb_cap: 0,
            lb_staging: UniformStaging::default(),
            lb_binds: Vec::new(),
            uniform_gen: 0,
            frame_count: 0,
            batch: PreparedBatch::default(),
            pyr_requests: Vec::new(),
            resolved_specs: Vec::new(),
            resolved_lg: Vec::new(),
            resolved_pb: Vec::new(),
            resolved_lb: Vec::new(),
            records: HashMap::new(),
            seen_backdrops: Vec::new(),
            icon_views: HashMap::new(),
            seen_icons: HashSet::new(),
        }
    }

    pub(crate) fn set_quality_tier(&mut self, tier: OpticalQualityTier) {
        if self.quality_tier == tier {
            return;
        }
        self.quality_tier = tier;
        self.pyramid = None;
        self.lens_pyramid_pass = None;
        self.lens_blur_ready = false;
        self.lens_region = None;
        self.lg_binds.clear();
        self.pb_binds.clear();
        self.lb_binds.clear();
    }

    pub(crate) fn set_lens_cache_footprint(&mut self, rect_px: Option<[f32; 4]>) {
        self.lens_cache_footprint = rect_px.filter(|r| {
            r.iter().all(|v| v.is_finite()) && r[2] > 0.0 && r[3] > 0.0
        });
    }

    pub(crate) fn clear_frame_refs(&mut self) {
        self.lens_source = None;
        self.lens_origin_px = [0, 0];
        self.lens_size_px = [0, 0];
        self.lens_sites.clear();
        self.lens_pyramid = None;
        self.lens_blur_ready = false;
        self.lens_region = None;
        self.records.clear();
        self.lg_binds.clear();
        self.pb_binds.clear();
        self.si_binds.clear();
        self.lb_binds.clear();
        self.seen_backdrops.clear();
        self.icon_views.clear();
        self.seen_icons.clear();
        if let Some(p) = &mut self.pyramid {
            p.clear_backdrops();
        }
        if let Some(p) = &mut self.lens_pyramid_pass {
            p.clear_backdrops();
        }
    }

    pub(crate) fn note_pyramid_idle(&mut self) {
        if let Some(p) = &mut self.pyramid
            && p.note_idle_frame()
        {
            self.lg_binds.clear();
            self.pb_binds.clear();
            self.lb_binds.clear();
        }
        if let Some(p) = &mut self.lens_pyramid_pass
            && p.note_idle_frame()
        {
            self.lg_binds.clear();
            self.lb_binds.clear();
            self.lens_blur_ready = false;
        }
    }

    /// Releases the blur pyramid's GPU textures, external `lens_source` view, and bind groups that
    /// sample them when the window rests or is hidden. The next render re-imports `lens_source`
    /// and recreates the pyramid on demand.
    pub(crate) fn release_pyramid(&mut self) {
        self.pyramid = None;
        self.lens_pyramid_pass = None;
        self.lens_source = None;
        self.lens_origin_px = [0, 0];
        self.lens_size_px = [0, 0];
        self.lens_sites.clear();
        self.lens_blur_ready = false;
        self.lens_region = None;
        self.lens_pyramid = None;
        self.lg_binds.clear();
        self.pb_binds.clear();
        self.lb_binds.clear();
        self.seen_backdrops.clear();
    }

    pub(super) fn ensure_buf(
        device: &wgpu::Device,
        buf: &mut Option<wgpu::Buffer>,
        cap: &mut usize,
        need: usize,
        stride: u64,
        label: &str,
        generation: &mut u64,
    ) -> bool {
        if need <= *cap {
            return false;
        }
        let max_slots = (device.limits().max_buffer_size.min(u32::MAX as u64) / stride) as usize;
        let target = need.next_power_of_two().max(INITIAL_CAPACITY).min(max_slots);
        if target <= *cap {
            return false;
        }
        *buf = Some(make_uniform_buffer(device, label, target, stride));
        *cap = target;
        *generation = generation.wrapping_add(1);
        true
    }

    pub(crate) fn handle_phase(
        &mut self,
        device: &wgpu::Device,
        phase: EffectPhase<'_, '_>,
        site: &EffectSite<'_>,
    ) {
        let Some(&rec) = self.records.get(&site.index) else {
            return;
        };
        match phase {
            EffectPhase::Backdrop(encoder) => {
                let desktop = self.lens_sites.contains(&site.index);
                let source = if desktop {
                    self.lens_source.as_ref()
                } else {
                    site.backdrop
                };
                let pyr_opt = if desktop {
                    &mut self.lens_pyramid_pass
                } else {
                    &mut self.pyramid
                };
                let (Some(bd), Some(pyr)) = (source, pyr_opt) else {
                    return;
                };
                if !self.seen_backdrops.contains(bd) {
                    self.seen_backdrops.push(bd.clone());
                }
                let needs_pyr = match rec {
                    PreparedKind::LiquidGlass {
                        needs_backdrop,
                        needs_pyramid,
                        ..
                    } => needs_backdrop && needs_pyramid,
                    PreparedKind::ProgressiveBlur {
                        needs_backdrop,
                        needs_pyramid,
                        ..
                    } => needs_backdrop && needs_pyramid,
                    PreparedKind::LiquidBridge {
                        needs_backdrop,
                        needs_pyramid,
                        ..
                    } => needs_backdrop && needs_pyramid,
                    PreparedKind::ConicWheel { .. }
                    | PreparedKind::SquircleIcon { .. }
                    | PreparedKind::AnalyticDot { .. } => false,
                };
                // Desktop lenses own `lens_pyramid_pass` so local in-window blurs (e.g. expanded
                // folder panels encoded inside nested isolated layers) write into `self.pyramid`
                // without ever overwriting the outer desktop lens blur.
                if needs_pyr && !(desktop && self.lens_blur_ready) {
                    let key = if desktop {
                        self.lens_pyramid.unwrap_or(site.index)
                    } else {
                        site.index
                    };
                    pyr.encode_for(device, encoder, bd, key);
                    if desktop {
                        self.lens_blur_ready = true;
                    }
                }
            }
            EffectPhase::Draw(rpass) => {
                self.draw_site(device, rpass, site, rec);
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn set_lens_source_for_test(&mut self, view: wgpu::TextureView) {
        self.lens_source = Some(view);
        self.lens_origin_px = [0, 0];
        self.lens_size_px = [0, 0];
        self.lens_blur_ready = false;
    }

    #[cfg(test)]
    pub(crate) fn set_lens_source_subrect_for_test(
        &mut self,
        view: wgpu::TextureView,
        origin_px: [i32; 2],
        size_px: [u32; 2],
    ) {
        self.lens_source = Some(view);
        self.lens_origin_px = origin_px;
        self.lens_size_px = size_px;
        self.lens_blur_ready = false;
    }

    #[cfg(test)]
    pub(crate) fn has_lens_source_for_test(&self) -> bool {
        self.lens_source.is_some()
    }

    #[cfg(test)]
    pub(crate) fn lens_blur_ready_for_test(&self) -> bool {
        self.lens_blur_ready
    }

    #[cfg(test)]
    pub(crate) fn lens_pyramid_generation_for_test(&self) -> Option<u64> {
        self.lens_pyramid_pass.as_ref().map(PyramidPass::generation)
    }

    #[cfg(test)]
    pub(crate) fn lens_pyramid_format_for_test(&self) -> Option<wgpu::TextureFormat> {
        self.lens_pyramid_pass
            .as_ref()
            .map(PyramidPass::texture_format)
    }

    #[cfg(test)]
    pub(crate) fn prepared_lg_flags_for_test(&self) -> Vec<u32> {
        self.batch
            .lg_uniforms
            .iter()
            .map(|u| u.viewport_flags[3] as u32)
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn prepared_lb_flags_for_test(&self) -> Vec<u32> {
        self.batch
            .lb_uniforms
            .iter()
            .map(|u| u.viewport_flags[3] as u32)
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn encode_lens_pyramid_for_test(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        if let Some(key) = self.lens_pyramid
            && let (Some(lv), Some(lp)) = (
                self.lens_source.as_ref(),
                self.lens_pyramid_pass.as_mut(),
            )
        {
            lp.encode_for(device, encoder, lv, key);
            self.lens_blur_ready = true;
        }
    }

    pub(crate) fn end_frame(&mut self) {
        let seen = &self.seen_backdrops;
        self.lg_binds
            .retain(|(key, _, _, _)| key.as_ref().is_none_or(|v| seen.contains(v)));
        self.pb_binds
            .retain(|(key, _, _)| key.as_ref().is_none_or(|v| seen.contains(v)));
        self.lb_binds
            .retain(|(key, _, _, _)| key.as_ref().is_none_or(|v| seen.contains(v)));
        if let Some(p) = &mut self.pyramid {
            p.retain_backdrops(seen);
        }
        if let Some(p) = &mut self.lens_pyramid_pass {
            p.retain_backdrops(seen);
        }
        let seen_icons = &self.seen_icons;
        self.si_binds.retain(|id, _| seen_icons.contains(id));
        self.icon_views.clear();
        self.frame_count = self.frame_count.wrapping_add(1);
        if self.frame_count.is_multiple_of(ICON_RETAIN_INTERVAL_FRAMES) {
            self.cache.retain_live_icons();
        }
    }
}
