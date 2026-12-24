use std::mem::size_of;

use rune::render::EffectSite;
use rune::wgpu;

use super::descriptors::{LG_SLOT, SLOT};
use super::pass::{LensPyramidPlan, OpticalPass, PreResolvedSpec, PreparedBatch, PreparedKind};
use crate::pyramid::{
    PyramidPass, pyramid_request_for_liquid_bridge, pyramid_request_for_liquid_glass,
    pyramid_request_for_progressive_blur,
};
use crate::quality::OPTICAL_FLAG_LOW_COST_IGPU;
use crate::spec::{
    AnalyticDotUniform, ConicWheelUniform, LiquidBridgeSpec, LiquidGlassSpec, MARK_ANALYTIC_DOT,
    MARK_CONIC_WHEEL, MARK_LIQUID_BRIDGE, MARK_LIQUID_GLASS, MARK_PROGRESSIVE_BLUR,
    MARK_SQUIRCLE_ICON, MARK_VIBRANT_BLEND, ProgressiveBlurSpec, SlotFrameUniform,
    is_optical_effect_mark, lookup_analytic_dot, lookup_conic_wheel, lookup_liquid_bridge,
    lookup_liquid_glass, lookup_progressive_blur, lookup_squircle_icon, read_liquid_bridge_pool,
    read_liquid_glass_pool, read_progressive_blur_pool,
};

/// Returns `true` when `outer` (`[x, y, w, h]`) fully encloses `inner` (`[x, y, w, h]`).
pub(crate) fn rect_contains_rect(outer: [f32; 4], inner: [f32; 4]) -> bool {
    if outer[2] <= 0.0 || outer[3] <= 0.0 || inner[2] <= 0.0 || inner[3] <= 0.0 {
        return false;
    }
    const EPS: f32 = 1e-3;
    inner[0] >= outer[0] - EPS
        && inner[1] >= outer[1] - EPS
        && (inner[0] + inner[2]) <= (outer[0] + outer[2]) + EPS
        && (inner[1] + inner[3]) <= (outer[1] + outer[3]) + EPS
}

/// Returns `true` when an already-rendered desktop-lens blur pyramid can be reused directly for
/// `bounds` without re-blurring (same sigma and lens source crop, and `bounds` fits inside the
/// previously blurred region).
pub(crate) fn can_reuse_lens_pyramid(
    lens_blur_ready: bool,
    cached: Option<LensPyramidPlan>,
    bounds: [f32; 4],
    sigma: f32,
    lens_origin: [i32; 2],
    lens_size: [u32; 2],
) -> bool {
    if !lens_blur_ready {
        return false;
    }
    let Some((cached_bounds, cached_sigma, cached_origin, cached_size)) = cached else {
        return false;
    };
    (sigma - cached_sigma).abs() <= 1e-4
        && lens_origin == cached_origin
        && lens_size == cached_size
        && rect_contains_rect(cached_bounds, bounds)
}

/// Shifts a desktop-lens slot's window-space uniforms into `lens_source`-local coordinates so
/// `liquid_glass.wgsl` samples `p / viewport_flags.xy` at `(p_win - lens_origin) / lens_size`
/// while vertex projection (`p - projection.xy`), SDF, clip, and `pyramid_place` remain exact in
/// screen space with zero WGSL changes and zero DXBC cache misses.
pub(crate) fn shift_desktop_lens_uniforms(
    slot_u: &mut SlotFrameUniform,
    rect: [f32; 4],
    pyramid_place: [f32; 4],
    lens_origin_px: [i32; 2],
    lens_size_px: [u32; 2],
    frame_size: (u32, u32),
) -> ([f32; 4], [f32; 4], (u32, u32)) {
    let ox = lens_origin_px[0] as f32;
    let oy = lens_origin_px[1] as f32;
    slot_u.projection[0] -= ox;
    slot_u.projection[1] -= oy;
    slot_u.rect[0] -= ox;
    slot_u.rect[1] -= oy;
    slot_u.clip[0] -= ox;
    slot_u.clip[1] -= oy;
    slot_u.clip[2] -= ox;
    slot_u.clip[3] -= oy;
    let shifted_rect = [rect[0] - ox, rect[1] - oy, rect[2], rect[3]];
    let shifted_pyr = [
        pyramid_place[0] - ox,
        pyramid_place[1] - oy,
        pyramid_place[2],
        pyramid_place[3],
    ];
    let effective_vp = if lens_size_px[0] > 0 && lens_size_px[1] > 0 {
        (lens_size_px[0], lens_size_px[1])
    } else {
        frame_size
    };
    (shifted_rect, shifted_pyr, effective_vp)
}

impl OpticalPass {
    pub(crate) fn prepare_sites(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        sites: &[EffectSite<'_>],
        frame_size: (u32, u32),
    ) -> bool {
        self.records.clear();
        self.lens_sites.clear();
        self.lens_pyramid = None;
        self.seen_backdrops.clear();
        self.icon_views.clear();
        self.seen_icons.clear();
        let (vw, vh) = frame_size;
        if sites.is_empty() || vw == 0 || vh == 0 {
            self.clear_frame_refs();
            self.note_pyramid_idle();
            return false;
        }

        self.prepare_pyramids(device, queue, sites, frame_size);

        self.batch.clear();
        for (i, site) in sites.iter().enumerate() {
            let pre_spec = self.resolved_specs[i];
            self.prepare_site(device, queue, site, pre_spec, frame_size);
        }

        if self.records.is_empty() {
            return false;
        }

        self.ensure_pipelines(device);
        let (slot_rebuilt, cw_rebuilt, ad_rebuilt) = self.ensure_uniform_buffers(device);
        self.rebuild_simple_bind_groups(device, slot_rebuilt, cw_rebuilt, ad_rebuilt);
        self.upload_batch(queue);
        self.batch.icons_changed
    }

    fn prepare_pyramids(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        sites: &[EffectSite<'_>],
        frame_size: (u32, u32),
    ) {
        self.pyr_requests.clear();
        self.resolved_specs.clear();
        self.resolved_lg.clear();
        self.resolved_pb.clear();
        self.resolved_lb.clear();
        self.resolved_specs.reserve(sites.len());

        let mut desktop_request: Option<(u32, [f32; 4], f32, bool)> = None;
        let mut lg_pool = None;
        let mut pb_pool = None;
        let mut lb_pool = None;
        for site in sites {
            if !is_optical_effect_mark(site.mark) {
                self.resolved_specs.push(PreResolvedSpec::Unchecked);
                continue;
            }
            let handle = site.data[0].to_bits();
            match site.mark {
                MARK_LIQUID_GLASS => {
                    let pool = lg_pool.get_or_insert_with(read_liquid_glass_pool);
                    if let Some(mut spec) = pool.lookup(handle) {
                        // All desktop lenses use one cropped input and one blur pyramid.
                        // Keep local UI effects (e.g. slider thumbs) on their own backdrop.
                        let desktop = self.lens_source.is_some()
                            && spec.lip_bezel
                            && spec.frost_radius > 0.0
                            && !spec.reduce_transparency
                            && spec.physical.is_some();
                        if desktop && let Some(physical) = &mut spec.physical {
                            // Leave a little of the native backdrop visible under the filtered lens.
                            physical.frost_mix =
                                if spec.directional_specular_rim { 0.88 } else { 0.68 };
                            // For mist-backed floating cards, cap the internal lens blur radius
                            // to Dock-matched Liquid Glass clarity (<= 11 DIP, matching ~25-28%
                            // blur) so high global `blur = 100` keeps CenterMist dreamy while
                            // cards stay luminous and cohesive with the Dock instead of turning
                            // into flat uniform frosted gray slabs.
                            if self.lens_backdrop_tint[3] > 0.001 && spec.base_fills[0].0[3] <= 0.01
                            {
                                spec.frost_radius = spec.frost_radius.min(11.0);
                            }
                        }
                        if let Some((rect, sigma, down_only)) = pyramid_request_for_liquid_glass(
                            &spec,
                            site.instance.rect,
                            site.scale,
                        ) {
                            if desktop {
                                self.lens_sites.insert(site.index);
                                let (_, bounds, _, _) = desktop_request
                                    .get_or_insert((site.index, rect, sigma, down_only));
                                for axis in 0..2 {
                                    let end = (bounds[axis] + bounds[axis + 2])
                                        .max(rect[axis] + rect[axis + 2]);
                                    bounds[axis] = bounds[axis].min(rect[axis]);
                                    bounds[axis + 2] = end - bounds[axis];
                                }
                            } else {
                                self.pyr_requests.push((site.index, rect, sigma, down_only));
                            }
                        }
                        let idx = self.resolved_lg.len();
                        self.resolved_lg.push(spec);
                        self.resolved_specs.push(PreResolvedSpec::LiquidGlass(idx));
                    } else {
                        self.resolved_specs.push(PreResolvedSpec::Missing);
                    }
                }
                MARK_PROGRESSIVE_BLUR | MARK_VIBRANT_BLEND => {
                    let pool = pb_pool.get_or_insert_with(read_progressive_blur_pool);
                    if let Some(spec) = pool.lookup(handle) {
                        if site.mark == MARK_PROGRESSIVE_BLUR
                            && let Some((rect, sigma, down_only)) =
                                pyramid_request_for_progressive_blur(
                                    &spec,
                                    site.instance.rect,
                                    site.scale,
                                )
                        {
                            self.pyr_requests.push((site.index, rect, sigma, down_only));
                        }
                        let idx = self.resolved_pb.len();
                        self.resolved_pb.push(spec);
                        self.resolved_specs.push(PreResolvedSpec::ProgressiveBlur(idx));
                    } else {
                        self.resolved_specs.push(PreResolvedSpec::Missing);
                    }
                }
                MARK_LIQUID_BRIDGE => {
                    let pool = lb_pool.get_or_insert_with(read_liquid_bridge_pool);
                    if let Some(spec) = pool.lookup(handle) {
                        let desktop = self.lens_source.is_some() && spec.needs_backdrop();
                        if desktop {
                            self.lens_sites.insert(site.index);
                        }
                        if let Some((rect, sigma, down_only)) = pyramid_request_for_liquid_bridge(
                            &spec,
                            site.instance.rect,
                            site.scale,
                        ) {
                            if desktop {
                                let (_, bounds, _, _) = desktop_request
                                    .get_or_insert((site.index, rect, sigma, down_only));
                                for axis in 0..2 {
                                    let end = (bounds[axis] + bounds[axis + 2])
                                        .max(rect[axis] + rect[axis + 2]);
                                    bounds[axis] = bounds[axis].min(rect[axis]);
                                    bounds[axis + 2] = end - bounds[axis];
                                }
                            } else {
                                self.pyr_requests.push((site.index, rect, sigma, down_only));
                            }
                        }
                        let idx = self.resolved_lb.len();
                        self.resolved_lb.push(spec);
                        self.resolved_specs.push(PreResolvedSpec::LiquidBridge(idx));
                    } else {
                        self.resolved_specs.push(PreResolvedSpec::Missing);
                    }
                }
                _ => self.resolved_specs.push(PreResolvedSpec::Unchecked),
            }
        }
        drop(lg_pool);
        drop(pb_pool);
        drop(lb_pool);
        self.update_pyramid_passes(device, queue, frame_size, desktop_request);
    }

    fn update_pyramid_passes(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame_size: (u32, u32),
        desktop_request: Option<(u32, [f32; 4], f32, bool)>,
    ) {
        // Hover and magnification animations can repaint the UI without a new capture.
        // Reuse the previous blur whenever sigma, source crop, and allocation match and the
        // current bounds fit inside either the configured cache footprint or the cached region.
        let lens_origin_i = self.lens_origin_px;
        let lens_size_u = if self.lens_size_px[0] > 0 && self.lens_size_px[1] > 0 {
            self.lens_size_px
        } else {
            [frame_size.0, frame_size.1]
        };
        let effective_request = if let Some((site_idx, raw_bounds, sigma, down_only)) = desktop_request
        {
            let target_bounds = self
                .lens_cache_footprint
                .filter(|&fp| rect_contains_rect(fp, raw_bounds))
                .unwrap_or(raw_bounds);
            let reused = can_reuse_lens_pyramid(
                self.lens_blur_ready,
                self.lens_region,
                target_bounds,
                sigma,
                lens_origin_i,
                lens_size_u,
            );
            let blur_bounds = if reused {
                self.lens_region.map_or(target_bounds, |(cached, _, _, _)| cached)
            } else {
                self.lens_blur_ready = false;
                self.lens_region = Some((target_bounds, sigma, lens_origin_i, lens_size_u));
                target_bounds
            };
            Some((site_idx, blur_bounds, sigma, down_only))
        } else {
            self.lens_blur_ready = false;
            self.lens_region = None;
            None
        };
        if let Some(request) = effective_request {
            self.lens_pyramid = Some(request.0);
            if self.lens_pyramid_pass.is_none() {
                let warmed = self.cache.warmed_pyramid(device, self.quality_tier);
                self.lens_pyramid_pass =
                    Some(PyramidPass::new_with_tier(device, warmed, self.quality_tier));
            }
            if let Some(p) = &mut self.lens_pyramid_pass {
                let generation = p.generation();
                let evicted = p.prepare_with_source_rect(
                    device,
                    queue,
                    [lens_origin_i[0] as f32, lens_origin_i[1] as f32],
                    (lens_size_u[0], lens_size_u[1]),
                    &[request],
                );
                if evicted {
                    self.lg_binds.clear();
                    self.lb_binds.clear();
                }
                self.lens_blur_ready &= generation == p.generation();
            }
        } else if let Some(p) = &mut self.lens_pyramid_pass
            && p.prepare(device, queue, frame_size, &[])
        {
            self.lg_binds.clear();
            self.lb_binds.clear();
            self.lens_blur_ready = false;
        }
        if !self.pyr_requests.is_empty() {
            if self.pyramid.is_none() {
                let warmed = self.cache.warmed_pyramid(device, self.quality_tier);
                self.pyramid =
                    Some(PyramidPass::new_with_tier(device, warmed, self.quality_tier));
            }
            if let Some(p) = &mut self.pyramid
                && p.prepare(device, queue, frame_size, &self.pyr_requests)
            {
                self.lg_binds.clear();
                self.pb_binds.clear();
                self.lb_binds.clear();
            }
        } else if let Some(p) = &mut self.pyramid
            && p.prepare(device, queue, frame_size, &[])
        {
            self.lg_binds.clear();
            self.pb_binds.clear();
            self.lb_binds.clear();
        }
    }

    fn prepare_site(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        site: &EffectSite<'_>,
        pre_spec: PreResolvedSpec,
        frame_size: (u32, u32),
    ) {
        if !is_optical_effect_mark(site.mark) || matches!(pre_spec, PreResolvedSpec::Missing) {
            return;
        }
        let handle = site.data[0].to_bits();
        let presence = site.opacity.clamp(0.0, 1.0);
        let scale = site.scale.max(0.5);
        let slot_u = SlotFrameUniform {
            projection: [
                site.origin[0],
                site.origin[1],
                site.size[0].max(1) as f32,
                site.size[1].max(1) as f32,
            ],
            rect: site.instance.rect,
            radii: site.instance.radii,
            clip: site.instance.clip,
            fade: site.instance.fade,
            param0: [presence, 0.0, site.fade_stops[0], site.fade_stops[1]],
            data: site.data,
        };

        match (site.mark, pre_spec) {
            (MARK_LIQUID_GLASS, PreResolvedSpec::LiquidGlass(idx)) => {
                let spec = self.resolved_lg[idx];
                self.prepare_liquid_glass(site, spec, slot_u, presence, scale, frame_size);
            }
            (MARK_LIQUID_GLASS, _) => {
                if let Some(spec) = lookup_liquid_glass(handle) {
                    self.prepare_liquid_glass(site, spec, slot_u, presence, scale, frame_size);
                }
            }
            (MARK_PROGRESSIVE_BLUR | MARK_VIBRANT_BLEND, PreResolvedSpec::ProgressiveBlur(idx)) => {
                let spec = self.resolved_pb[idx];
                self.prepare_progressive_blur(site, spec, slot_u, presence, scale, frame_size);
            }
            (MARK_PROGRESSIVE_BLUR | MARK_VIBRANT_BLEND, _) => {
                if let Some(spec) = lookup_progressive_blur(handle) {
                    self.prepare_progressive_blur(site, spec, slot_u, presence, scale, frame_size);
                }
            }
            (MARK_CONIC_WHEEL, _) => {
                self.prepare_conic_wheel(site, handle, slot_u, presence, scale);
            }
            (MARK_SQUIRCLE_ICON, _) => {
                self.prepare_squircle_icon(device, queue, site, handle, slot_u, presence, scale);
            }
            (MARK_ANALYTIC_DOT, _) => {
                self.prepare_analytic_dot(site, handle, slot_u, presence, scale);
            }
            (MARK_LIQUID_BRIDGE, PreResolvedSpec::LiquidBridge(idx)) => {
                let spec = self.resolved_lb[idx];
                self.prepare_liquid_bridge(site, spec, slot_u, presence, scale, frame_size);
            }
            (MARK_LIQUID_BRIDGE, _) => {
                if let Some(spec) = lookup_liquid_bridge(handle) {
                    self.prepare_liquid_bridge(site, spec, slot_u, presence, scale, frame_size);
                }
            }
            _ => {}
        }
    }

    fn prepare_liquid_glass(
        &mut self,
        site: &EffectSite<'_>,
        spec: LiquidGlassSpec,
        mut slot_u: SlotFrameUniform,
        presence: f32,
        scale: f32,
        frame_size: (u32, u32),
    ) {
        let (vw, vh) = frame_size;
        let vw_f = vw.max(1) as f32;
        let vh_f = vh.max(1) as f32;
        PreparedBatch::push_format(&mut self.batch.lg_formats, site.format);
        let desktop = self.lens_sites.contains(&site.index);
        let key = if desktop {
            self.lens_pyramid.unwrap_or(site.index)
        } else {
            site.index
        };
        let pyr = if desktop {
            self.lens_pyramid_pass.as_ref()
        } else {
            self.pyramid.as_ref()
        }
        .and_then(|p| p.record_info(key));
        let has_pyramid = pyr.is_some() && spec.needs_pyramid();
        let pyramid_place = pyr.map_or([0.0, 0.0, vw_f, vh_f], |p| p.place);
        let (rect_for_u, pyr_place_for_u, effective_vp) = if desktop {
            shift_desktop_lens_uniforms(
                &mut slot_u,
                site.instance.rect,
                pyramid_place,
                self.lens_origin_px,
                self.lens_size_px,
                frame_size,
            )
        } else {
            (site.instance.rect, pyramid_place, frame_size)
        };
        let mut u = spec.to_uniform(
            rect_for_u,
            site.instance.radii.map(f32::abs),
            scale,
            presence,
            pyr_place_for_u,
            effective_vp,
            site.srgb_blend,
            has_pyramid,
        );
        let mut extra_flags = 0u32;
        if desktop && has_pyramid {
            extra_flags |= 4096;
            if self.lens_backdrop_tint[3] > 0.001 && spec.base_fills[0].0[3] <= 0.01 {
                extra_flags |= 8192;
            }
        }
        if self.quality_tier.is_low_cost_igpu() {
            extra_flags |= OPTICAL_FLAG_LOW_COST_IGPU;
        }
        if extra_flags != 0 {
            let base_flags = u.viewport_flags[3] as u32;
            u.viewport_flags[3] = (base_flags | extra_flags) as f32;
        }
        let slot = self.batch.lg_uniforms.len();
        self.batch.lg_uniforms.push(u);
        let frame_slot = self.batch.frame_uniforms.len();
        self.batch.frame_uniforms.push(slot_u);
        self.records.insert(
            site.index,
            PreparedKind::LiquidGlass {
                slot,
                frame_slot,
                needs_backdrop: spec.needs_backdrop(),
                needs_pyramid: has_pyramid,
                bleed_px: spec.bleed_pt() * scale + 2.0,
            },
        );
    }

    fn prepare_progressive_blur(
        &mut self,
        site: &EffectSite<'_>,
        spec: ProgressiveBlurSpec,
        slot_u: SlotFrameUniform,
        presence: f32,
        scale: f32,
        frame_size: (u32, u32),
    ) {
        let (vw, vh) = frame_size;
        let vw_f = vw.max(1) as f32;
        let vh_f = vh.max(1) as f32;
        PreparedBatch::push_format(&mut self.batch.pb_formats, site.format);
        let pyr = self.pyramid.as_ref().and_then(|p| p.record_info(site.index));
        let has_pyramid = pyr.is_some() && spec.needs_pyramid();
        let pyramid_extent = pyr.map_or([vw_f, vh_f], |p| [p.place[2], p.place[3]]);
        let lvl_offset = pyr.map_or(0, |p| p.level_offset);
        let u = spec.to_uniform(
            site.instance.rect,
            scale,
            presence,
            frame_size,
            pyramid_extent,
            site.srgb_blend,
            has_pyramid,
        );
        let slot = self.batch.pb_uniforms.len();
        self.batch.pb_uniforms.push(u);
        let frame_slot = self.batch.frame_uniforms.len();
        self.batch.frame_uniforms.push(slot_u);
        self.records.insert(
            site.index,
            PreparedKind::ProgressiveBlur {
                slot,
                frame_slot,
                needs_backdrop: spec.needs_backdrop(),
                needs_pyramid: has_pyramid,
                lvl_offset,
            },
        );
    }

    fn prepare_conic_wheel(
        &mut self,
        site: &EffectSite<'_>,
        handle: u32,
        slot_u: SlotFrameUniform,
        presence: f32,
        scale: f32,
    ) {
        let Some(spec) = lookup_conic_wheel(handle) else {
            return;
        };
        PreparedBatch::push_format(&mut self.batch.cw_formats, site.format);
        let u = ConicWheelUniform {
            params: [
                spec.inner_border_alpha.clamp(0.0, 1.0),
                spec.angle_offset_rad,
                scale,
                presence,
            ],
            style: [if site.srgb_blend { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0],
        };
        let slot = self.batch.cw_uniforms.len();
        self.batch.cw_uniforms.push(u);
        let frame_slot = self.batch.frame_uniforms.len();
        self.batch.frame_uniforms.push(slot_u);
        self.records
            .insert(site.index, PreparedKind::ConicWheel { slot, frame_slot });
    }

    fn prepare_squircle_icon(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        site: &EffectSite<'_>,
        handle: u32,
        slot_u: SlotFrameUniform,
        presence: f32,
        scale: f32,
    ) {
        let Some(spec) = lookup_squircle_icon(handle) else {
            return;
        };
        PreparedBatch::push_format(&mut self.batch.si_formats, site.format);
        let icon_id = spec.icon.id();
        let (view, icon_gen) = self.cache.ensure_icon_view(device, queue, &spec.icon);
        if self
            .si_binds
            .get(&icon_id)
            .is_some_and(|&(_, igen, _)| igen != icon_gen)
        {
            self.batch.icons_changed = true;
        }
        self.seen_icons.insert(icon_id);
        self.icon_views.entry(icon_id).or_insert(view);
        let u = spec.to_uniform(scale, presence, site.srgb_blend);
        let slot = self.batch.si_uniforms.len();
        self.batch.si_uniforms.push(u);
        let frame_slot = self.batch.frame_uniforms.len();
        self.batch.frame_uniforms.push(slot_u);
        self.records.insert(
            site.index,
            PreparedKind::SquircleIcon {
                slot,
                frame_slot,
                icon_id,
                icon_gen,
            },
        );
    }

    fn prepare_analytic_dot(
        &mut self,
        site: &EffectSite<'_>,
        handle: u32,
        slot_u: SlotFrameUniform,
        presence: f32,
        scale: f32,
    ) {
        let Some(spec) = lookup_analytic_dot(handle) else {
            return;
        };
        PreparedBatch::push_format(&mut self.batch.ad_formats, site.format);
        let u = spec.to_uniform(scale, presence, site.srgb_blend);
        let slot = self.batch.ad_uniforms.len();
        self.batch.ad_uniforms.push(u);
        let frame_slot = self.batch.frame_uniforms.len();
        self.batch.frame_uniforms.push(slot_u);
        self.records
            .insert(site.index, PreparedKind::AnalyticDot { slot, frame_slot });
    }

    fn prepare_liquid_bridge(
        &mut self,
        site: &EffectSite<'_>,
        spec: LiquidBridgeSpec,
        mut slot_u: SlotFrameUniform,
        presence: f32,
        scale: f32,
        frame_size: (u32, u32),
    ) {
        let (vw, vh) = frame_size;
        let vw_f = vw.max(1) as f32;
        let vh_f = vh.max(1) as f32;
        PreparedBatch::push_format(&mut self.batch.lb_formats, site.format);
        let desktop = self.lens_sites.contains(&site.index);
        let key = if desktop {
            self.lens_pyramid.unwrap_or(site.index)
        } else {
            site.index
        };
        let pyr = if desktop {
            self.lens_pyramid_pass.as_ref()
        } else {
            self.pyramid.as_ref()
        }
        .and_then(|p| p.record_info(key));
        let has_pyramid = pyr.is_some() && spec.needs_pyramid();
        let pyramid_place = pyr.map_or([0.0, 0.0, vw_f, vh_f], |p| p.place);
        let (rect_for_u, pyr_place_for_u, effective_vp) = if desktop {
            shift_desktop_lens_uniforms(
                &mut slot_u,
                site.instance.rect,
                pyramid_place,
                self.lens_origin_px,
                self.lens_size_px,
                frame_size,
            )
        } else {
            (site.instance.rect, pyramid_place, frame_size)
        };
        let mut u = spec.to_uniform(
            rect_for_u,
            scale,
            presence,
            pyr_place_for_u,
            effective_vp,
            site.srgb_blend,
            has_pyramid,
            desktop,
        );
        if self.quality_tier.is_low_cost_igpu() {
            let base_flags = u.viewport_flags[3] as u32;
            u.viewport_flags[3] = (base_flags | OPTICAL_FLAG_LOW_COST_IGPU) as f32;
        }
        let slot = self.batch.lb_uniforms.len();
        self.batch.lb_uniforms.push(u);
        let frame_slot = self.batch.frame_uniforms.len();
        self.batch.frame_uniforms.push(slot_u);
        self.records.insert(
            site.index,
            PreparedKind::LiquidBridge {
                slot,
                frame_slot,
                needs_backdrop: spec.needs_backdrop(),
                needs_pyramid: has_pyramid,
                bleed_px: spec.bleed_pt() * scale + 2.0,
            },
        );
    }

    fn ensure_pipelines(&mut self, device: &wgpu::Device) {
        for &fmt in &self.batch.lg_formats {
            self.lg_pipelines
                .entry(fmt)
                .or_insert_with(|| self.cache.lg.pipeline(device, fmt).1);
        }
        for &fmt in &self.batch.pb_formats {
            self.pb_pipelines
                .entry(fmt)
                .or_insert_with(|| self.cache.pb.pipeline(device, fmt).1);
        }
        for &fmt in &self.batch.cw_formats {
            self.cw_pipelines
                .entry(fmt)
                .or_insert_with(|| self.cache.cw.pipeline(device, fmt).1);
        }
        for &fmt in &self.batch.si_formats {
            self.si_pipelines
                .entry(fmt)
                .or_insert_with(|| self.cache.si.pipeline(device, fmt).1);
        }
        for &fmt in &self.batch.ad_formats {
            self.ad_pipelines
                .entry(fmt)
                .or_insert_with(|| self.cache.ad.pipeline(device, fmt).1);
        }
        for &fmt in &self.batch.lb_formats {
            self.lb_pipelines
                .entry(fmt)
                .or_insert_with(|| self.cache.lb.pipeline(device, fmt).1);
        }
    }

    fn ensure_uniform_buffers(&mut self, device: &wgpu::Device) -> (bool, bool, bool) {
        let slot_rebuilt = Self::ensure_buf(
            device,
            &mut self.slot_uniforms,
            &mut self.slot_cap,
            self.batch.frame_uniforms.len(),
            SLOT,
            "optical slot frame uniforms",
            &mut self.uniform_gen,
        );
        let lg_rebuilt = Self::ensure_buf(
            device,
            &mut self.lg_uniforms,
            &mut self.lg_cap,
            self.batch.lg_uniforms.len(),
            LG_SLOT,
            "liquid glass uniforms",
            &mut self.uniform_gen,
        );
        let pb_rebuilt = Self::ensure_buf(
            device,
            &mut self.pb_uniforms,
            &mut self.pb_cap,
            self.batch.pb_uniforms.len(),
            SLOT,
            "progressive blur uniforms",
            &mut self.uniform_gen,
        );
        let cw_rebuilt = Self::ensure_buf(
            device,
            &mut self.cw_uniforms,
            &mut self.cw_cap,
            self.batch.cw_uniforms.len(),
            SLOT,
            "conic wheel uniforms",
            &mut self.uniform_gen,
        );
        let si_rebuilt = Self::ensure_buf(
            device,
            &mut self.si_uniforms,
            &mut self.si_cap,
            self.batch.si_uniforms.len(),
            SLOT,
            "squircle icon uniforms",
            &mut self.uniform_gen,
        );
        let ad_rebuilt = Self::ensure_buf(
            device,
            &mut self.ad_uniforms,
            &mut self.ad_cap,
            self.batch.ad_uniforms.len(),
            SLOT,
            "analytic dot uniforms",
            &mut self.uniform_gen,
        );
        let lb_rebuilt = Self::ensure_buf(
            device,
            &mut self.lb_uniforms,
            &mut self.lb_cap,
            self.batch.lb_uniforms.len(),
            SLOT,
            "liquid bridge uniforms",
            &mut self.uniform_gen,
        );
        if slot_rebuilt {
            self.slot_staging.invalidate();
        }
        if lg_rebuilt {
            self.lg_staging.invalidate();
        }
        if pb_rebuilt {
            self.pb_staging.invalidate();
        }
        if cw_rebuilt {
            self.cw_staging.invalidate();
        }
        if si_rebuilt {
            self.si_staging.invalidate();
        }
        if ad_rebuilt {
            self.ad_staging.invalidate();
        }
        if lb_rebuilt {
            self.lb_staging.invalidate();
        }
        if slot_rebuilt || lg_rebuilt {
            self.lg_binds.clear();
        }
        if slot_rebuilt || pb_rebuilt {
            self.pb_binds.clear();
        }
        if slot_rebuilt || si_rebuilt {
            self.si_binds.clear();
        }
        if slot_rebuilt || lb_rebuilt {
            self.lb_binds.clear();
        }
        (slot_rebuilt, cw_rebuilt, ad_rebuilt)
    }

    fn rebuild_simple_bind_groups(
        &mut self,
        device: &wgpu::Device,
        slot_rebuilt: bool,
        cw_rebuilt: bool,
        ad_rebuilt: bool,
    ) {
        if (slot_rebuilt || cw_rebuilt)
            && let (Some(slot_buf), Some(cw_buf)) = (&self.slot_uniforms, &self.cw_uniforms)
        {
            let layout = self.cache.cw.ensure_bind_layout(device);
            self.cw_bind = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("conic wheel"),
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: slot_buf,
                            offset: 0,
                            size: wgpu::BufferSize::new(size_of::<SlotFrameUniform>() as u64),
                        }),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: cw_buf,
                            offset: 0,
                            size: wgpu::BufferSize::new(size_of::<ConicWheelUniform>() as u64),
                        }),
                    },
                ],
            }));
        }
        if (slot_rebuilt || ad_rebuilt)
            && let (Some(slot_buf), Some(ad_buf)) = (&self.slot_uniforms, &self.ad_uniforms)
        {
            let layout = self.cache.ad.ensure_bind_layout(device);
            self.ad_bind = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("analytic dot"),
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: slot_buf,
                            offset: 0,
                            size: wgpu::BufferSize::new(size_of::<SlotFrameUniform>() as u64),
                        }),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: ad_buf,
                            offset: 0,
                            size: wgpu::BufferSize::new(size_of::<AnalyticDotUniform>() as u64),
                        }),
                    },
                ],
            }));
        }
    }

    fn upload_batch(&mut self, queue: &wgpu::Queue) {
        self.slot_staging.upload(
            queue,
            self.slot_uniforms.as_ref(),
            self.slot_cap,
            SLOT,
            &self.batch.frame_uniforms,
        );
        self.lg_staging.upload(
            queue,
            self.lg_uniforms.as_ref(),
            self.lg_cap,
            LG_SLOT,
            &self.batch.lg_uniforms,
        );
        self.pb_staging.upload(
            queue,
            self.pb_uniforms.as_ref(),
            self.pb_cap,
            SLOT,
            &self.batch.pb_uniforms,
        );
        self.cw_staging.upload(
            queue,
            self.cw_uniforms.as_ref(),
            self.cw_cap,
            SLOT,
            &self.batch.cw_uniforms,
        );
        self.si_staging.upload(
            queue,
            self.si_uniforms.as_ref(),
            self.si_cap,
            SLOT,
            &self.batch.si_uniforms,
        );
        self.ad_staging.upload(
            queue,
            self.ad_uniforms.as_ref(),
            self.ad_cap,
            SLOT,
            &self.batch.ad_uniforms,
        );
        self.lb_staging.upload(
            queue,
            self.lb_uniforms.as_ref(),
            self.lb_cap,
            SLOT,
            &self.batch.lb_uniforms,
        );
    }
}
