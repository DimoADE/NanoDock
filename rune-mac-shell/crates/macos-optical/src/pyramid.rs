//! Dual-filter Kawase backdrop blur pyramid shared across frosted `LiquidGlass` and
//! `ProgressiveBlur` slots.

use std::mem::{offset_of, size_of};

use bytemuck::{Pod, Zeroable};
use rune::wgpu;

use crate::dxbc;
use crate::quality::OpticalQualityTier;
use crate::spec::{
    BACKDROP_BLUR_WGSL, LiquidBridgeSpec, LiquidGlassSpec, ProgressiveBlurSpec,
};

pub(crate) const MAX_BACKDROP_BLURS: usize = 4;
pub(crate) const PYRAMID_IDLE_EVICT_FRAMES: u32 = 60;
pub(crate) const MIPS: u32 = 7;
pub(crate) const SLOT: u64 = 256;
pub(crate) const SLOTS: usize = MIPS as usize + 1;
pub(crate) const STEP: u32 = 1 << (MIPS - 1);
pub(crate) const SIGMAS: [f32; MIPS as usize] = [1.58, 4.53, 9.62, 19.51, 39.15, 78.36, 156.2];
// Kept at 16-bit float rather than `Rgba8Unorm`: the 7-level dual-filter pyramid averages and
// crossfades levels in display-encoded space, and its alpha feeds premultiplied glass compositing
// over transparent DirectComposition surfaces. Eight-bit intermediates quantise those averages
// (visible banding in dark-mode gradients and halos in translucent edges), so the 8 B/px
// precision is required for identical Light/Dark/Reduce Transparency output.
pub(crate) const LAYER_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct Level {
    pub(crate) w: [f32; 4],
    pub(crate) region: [f32; 4],
    pub(crate) map: [f32; 4],
    pub(crate) place: [f32; 4],
}

const _: () = {
    assert!(size_of::<Level>() == 64);
    assert!(offset_of!(Level, w) == 0);
    assert!(offset_of!(Level, region) == 16);
    assert!(offset_of!(Level, map) == 32);
    assert!(offset_of!(Level, place) == 48);
};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Plan {
    pub levels: usize,
    pub share: f32,
    pub region: [f32; 4],
    pub origin: [f32; 2],
    pub size: [u32; 2],
}

#[derive(Clone, Copy)]
pub(crate) struct PyramidRecordInfo {
    pub level_offset: u32,
    pub place: [f32; 4],
}

#[derive(Clone, Copy)]
struct Record {
    site_index: u32,
    slot: usize,
    levels: usize,
    region: [f32; 4],
    origin: [f32; 2],
    down_only: bool,
}

fn target_capacity(current: usize, count: usize, max_buffer_size: u64) -> usize {
    if count <= current {
        return current;
    }
    let stride = SLOTS as u64 * SLOT;
    let max_cap = (max_buffer_size.min(u32::MAX as u64) / stride) as usize;
    count
        .checked_next_power_of_two()
        .unwrap_or(usize::MAX)
        .max(MAX_BACKDROP_BLURS)
        .min(max_cap)
        .max(current)
}

pub(crate) fn levels(sigma: f32, top: usize) -> (usize, f32) {
    let top = top.clamp(1, SIGMAS.len() - 1);
    let sigma = sigma.clamp(SIGMAS[0], SIGMAS[top]);
    let n = (1..=top).find(|&n| sigma <= SIGMAS[n]).unwrap_or(top);
    let (a, b) = (SIGMAS[n - 1], SIGMAS[n]);
    (n, ((sigma * sigma - a * a) / (b * b - a * a)).clamp(0.0, 1.0))
}

#[cfg(test)]
pub(crate) fn plan_region_for_rect_in_bounds(
    rect: [f32; 4],
    sigma: f32,
    bounds: [f32; 4],
) -> Option<Plan> {
    plan_region_for_rect_in_bounds_with_top(rect, sigma, bounds, MIPS as usize - 1)
}

pub(crate) fn plan_region_for_rect_in_bounds_with_top(
    rect: [f32; 4],
    sigma: f32,
    bounds: [f32; 4],
    max_top: usize,
) -> Option<Plan> {
    let (n, share) = levels(sigma, max_top);
    let reach = sigma.min(SIGMAS[n]) * 3.0 + 2.0;
    let region = [
        (rect[0] - reach).max(bounds[0]),
        (rect[1] - reach).max(bounds[1]),
        (rect[0] + rect[2] + reach).min(bounds[2]),
        (rect[1] + rect[3] + reach).min(bounds[3]),
    ];
    if region[2] <= region[0] || region[3] <= region[1] {
        return None;
    }
    let align = (2u32 << n) as f32;
    let origin = [
        (region[0] / align).floor() * align,
        (region[1] / align).floor() * align,
    ];
    let size = [0, 1].map(|k| {
        ((((region[k + 2] - origin[k]) / 2.0).ceil() as u32).next_multiple_of(STEP)).max(STEP)
    });
    Some(Plan {
        levels: n,
        share,
        region,
        origin,
        size,
    })
}

/// Computes a high-water pyramid texture allocation size to prevent thrashing when hover
/// animations slightly oscillate a glass surface's width/height.
pub(crate) fn compute_high_water_pyramid_size(
    have: [u32; 2],
    need: [u32; 2],
    cap: [u32; 2],
) -> [u32; 2] {
    [0, 1].map(|k| {
        let req = need[k].max(STEP);
        let limit = cap[k].max(req);
        if have[k] == 0 {
            req.min(limit)
        } else if req > have[k] {
            req.saturating_add(STEP).next_multiple_of(STEP).min(limit)
        } else if have[k] > limit.saturating_add(STEP * 2) {
            limit
        } else {
            have[k]
        }
    })
}

pub(crate) fn level_scissor(
    region: [f32; 4],
    origin: [f32; 2],
    pyramid: [u32; 2],
    m: usize,
) -> (u32, u32, u32, u32) {
    let k = (2u32 << m) as f32;
    let (w, h) = ((pyramid[0] >> m).max(1), (pyramid[1] >> m).max(1));
    let x = (((region[0] - origin[0]) / k).floor() as u32)
        .saturating_sub(2)
        .min(w - 1);
    let y = (((region[1] - origin[1]) / k).floor() as u32)
        .saturating_sub(2)
        .min(h - 1);
    let r = (((region[2] - origin[0]) / k).ceil() as u32 + 2).min(w);
    let b = (((region[3] - origin[1]) / k).ceil() as u32 + 2).min(h);
    (x, y, r.max(x + 1), b.max(y + 1))
}

#[inline]
pub(crate) fn pyramid_request_for_liquid_glass(
    spec: &LiquidGlassSpec,
    rect: [f32; 4],
    scale: f32,
) -> Option<([f32; 4], f32, bool)> {
    if !spec.needs_pyramid() {
        return None;
    }
    let scale = scale.max(0.5);
    let bleed = spec.glass_bleed_pt() * scale;
    let expanded = [
        rect[0] - bleed,
        rect[1] - bleed,
        rect[2] + bleed * 2.0,
        rect[3] + bleed * 2.0,
    ];
    let sigma = (0.5 * spec.frost_radius * scale).max(0.5);
    Some((expanded, sigma, false))
}

#[inline]
pub(crate) fn pyramid_request_for_liquid_bridge(
    spec: &LiquidBridgeSpec,
    rect: [f32; 4],
    scale: f32,
) -> Option<([f32; 4], f32, bool)> {
    if !spec.needs_pyramid() {
        return None;
    }
    let scale = scale.max(0.5);
    let bleed = if spec.notch_edge != 0 {
        spec.bleed_pt() * scale
    } else {
        4.0 * scale
    };
    let expanded = [
        rect[0] - bleed,
        rect[1] - bleed,
        rect[2] + bleed * 2.0,
        rect[3] + bleed * 2.0,
    ];
    let sigma = (0.5 * spec.frost_radius_pt() * scale).max(0.5);
    Some((expanded, sigma, false))
}

#[inline]
pub(crate) fn pyramid_request_for_progressive_blur(
    spec: &ProgressiveBlurSpec,
    rect: [f32; 4],
    scale: f32,
) -> Option<([f32; 4], f32, bool)> {
    if !spec.needs_pyramid() {
        return None;
    }
    let scale = scale.max(0.5);
    let sigma = (spec.max_sigma_pt() * scale).max(1.58);
    Some((rect, sigma, true))
}

/// Shared immutable pyramid pipelines, bind layout, and sampler cached per GPU device.
pub(crate) struct WarmedPyramid {
    pub(crate) format: wgpu::TextureFormat,
    pub(crate) level_layout: wgpu::BindGroupLayout,
    pub(crate) down: wgpu::RenderPipeline,
    pub(crate) up: wgpu::RenderPipeline,
    pub(crate) sampler: wgpu::Sampler,
}

impl WarmedPyramid {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        Self::new_with_format(device, LAYER_FORMAT)
    }

    pub(crate) fn new_with_format(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let texture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let sampler_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        let levels_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: true,
                min_binding_size: wgpu::BufferSize::new(size_of::<Level>() as u64),
            },
            count: None,
        };
        let level_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("optical backdrop blur level"),
            entries: &[texture(0), texture(1), sampler_entry(2), levels_entry(3)],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("optical backdrop blur"),
            bind_group_layouts: &[Some(&level_layout)],
            immediate_size: 0,
        });
        let pass = |vertex: &wgpu::ShaderModule, fragment: &wgpu::ShaderModule, entry| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("optical backdrop blur"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: vertex,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: fragment,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let precompiled = dxbc::backdrop_blur(device, BACKDROP_BLUR_WGSL, |m| {
            (pass(&m[0], &m[1], "fs_down"), pass(&m[0], &m[2], "fs_up"))
        });
        let (down, up) = precompiled.unwrap_or_else(|| {
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("optical backdrop blur"),
                source: wgpu::ShaderSource::Wgsl(BACKDROP_BLUR_WGSL.into()),
            });
            (pass(&shader, &shader, "fs_down"), pass(&shader, &shader, "fs_up"))
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("optical backdrop blur"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            format,
            level_layout,
            down,
            up,
            sampler,
        }
    }

    #[inline]
    pub(crate) fn format(&self) -> wgpu::TextureFormat {
        self.format
    }
}

struct Pyramid {
    size: [u32; 2],
    down: Vec<wgpu::TextureView>,
    down_all: wgpu::TextureView,
    up: Vec<wgpu::TextureView>,
    down_binds: Vec<wgpu::BindGroup>,
    up_binds: Vec<(wgpu::BindGroup, Option<wgpu::BindGroup>)>,
    needs_initial_clear: bool,
    down_cleared_mask: u8,
    up_cleared_mask: u8,
}

type PlacedBlur = (u32, usize, f32, [f32; 4], [f32; 2], bool);

/// Per-renderer / per-compositor blur pyramid textures, level uniforms, and cached backdrop bindings.
pub(crate) struct PyramidPass {
    warmed: std::sync::Arc<WarmedPyramid>,
    quality_tier: OpticalQualityTier,
    dummy: wgpu::TextureView,
    uniforms: wgpu::Buffer,
    capacity: usize,
    pyramid: Option<Pyramid>,
    idle_frames: u32,
    generation: u64,
    first: Vec<(wgpu::TextureView, wgpu::BindGroup)>,
    records: Vec<Record>,
    placed: Vec<PlacedBlur>,
    levels: Vec<u8>,
}

impl PyramidPass {
    #[cfg(test)]
    pub(crate) fn new(device: &wgpu::Device, warmed: std::sync::Arc<WarmedPyramid>) -> Self {
        Self::new_with_tier(device, warmed, OpticalQualityTier::Full)
    }

    pub(crate) fn new_with_tier(
        device: &wgpu::Device,
        warmed: std::sync::Arc<WarmedPyramid>,
        quality_tier: OpticalQualityTier,
    ) -> Self {
        let dummy = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("optical pyramid stand-in"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: warmed.format(),
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let capacity = MAX_BACKDROP_BLURS;
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("optical pyramid levels"),
            size: (capacity * SLOTS) as u64 * SLOT,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            warmed,
            quality_tier,
            dummy,
            uniforms,
            capacity,
            pyramid: None,
            idle_frames: 0,
            generation: 0,
            first: Vec::new(),
            records: Vec::new(),
            placed: Vec::new(),
            levels: Vec::new(),
        }
    }

    pub(crate) fn clear_backdrops(&mut self) {
        self.first.clear();
        self.records.clear();
    }

    /// Records one frame in which no slot needed the blur pyramid and releases the
    /// `down`/`up` textures once [`PYRAMID_IDLE_EVICT_FRAMES`] consecutive idle frames elapse.
    /// Returns `true` when resident pyramid VRAM was released on this frame.
    pub(crate) fn note_idle_frame(&mut self) -> bool {
        if self.pyramid.is_none() {
            self.idle_frames = 0;
            return false;
        }
        self.idle_frames = self.idle_frames.saturating_add(1);
        if self.idle_frames >= PYRAMID_IDLE_EVICT_FRAMES {
            self.pyramid = None;
            self.first.clear();
            self.idle_frames = 0;
            self.generation = self.generation.wrapping_add(1);
            return true;
        }
        false
    }

    #[cfg(test)]
    pub(crate) fn has_pyramid(&self) -> bool {
        self.pyramid.is_some()
    }

    #[cfg(test)]
    pub(crate) fn needs_initial_clear(&self) -> bool {
        self.pyramid
            .as_ref()
            .is_some_and(|p| p.needs_initial_clear)
    }

    #[cfg(test)]
    pub(crate) fn pyramid_size(&self) -> Option<[u32; 2]> {
        self.pyramid.as_ref().map(|p| p.size)
    }

    #[cfg(test)]
    pub(crate) fn texture_format(&self) -> wgpu::TextureFormat {
        self.warmed.format()
    }

    pub(crate) fn retain_backdrops(&mut self, seen: &[wgpu::TextureView]) {
        self.first.retain(|(view, _)| seen.contains(view));
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) fn uniforms_buffer(&self) -> &wgpu::Buffer {
        &self.uniforms
    }

    pub(crate) fn pyramid_views(&self) -> Option<(&wgpu::TextureView, &wgpu::TextureView)> {
        self.pyramid.as_ref().map(|p| (&p.up[0], &p.down_all))
    }

    pub(crate) fn record_info(&self, site_index: u32) -> Option<PyramidRecordInfo> {
        let pyramid = self.pyramid.as_ref()?;
        let rec = self
            .records
            .iter()
            .find(|r| r.site_index == site_index)?;
        let extent = [pyramid.size[0] as f32 * 2.0, pyramid.size[1] as f32 * 2.0];
        Some(PyramidRecordInfo {
            level_offset: ((rec.slot * SLOTS) as u64 * SLOT) as u32,
            place: [rec.origin[0], rec.origin[1], extent[0], extent[1]],
        })
    }

    fn levels_binding(&self) -> wgpu::BindingResource<'_> {
        wgpu::BindingResource::Buffer(wgpu::BufferBinding {
            buffer: &self.uniforms,
            offset: 0,
            size: wgpu::BufferSize::new(size_of::<Level>() as u64),
        })
    }

    fn level_bind(
        &self,
        device: &wgpu::Device,
        src: &wgpu::TextureView,
        fine: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("optical backdrop blur level"),
            layout: &self.warmed.level_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(src),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(fine),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.warmed.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: self.levels_binding(),
                },
            ],
        })
    }

    fn ensure_capacity(&mut self, device: &wgpu::Device, count: usize) -> usize {
        let target = target_capacity(self.capacity, count, device.limits().max_buffer_size);
        if target <= self.capacity {
            return self.capacity;
        }
        let stride = SLOTS as u64 * SLOT;
        self.uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("optical pyramid levels"),
            size: target as u64 * stride,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.capacity = target;
        self.pyramid = None;
        self.idle_frames = 0;
        self.first.clear();
        self.generation = self.generation.wrapping_add(1);
        self.capacity
    }

    fn ensure_pyramid(&mut self, device: &wgpu::Device, need: [u32; 2], cap: [u32; 2]) {
        let have = self.pyramid.as_ref().map_or([0; 2], |p| p.size);
        let max_dim = device.limits().max_texture_dimension_2d.max(STEP);
        let clamped_cap = cap.map(|v| v.min(max_dim));
        let clamped_need = need.map(|v| v.min(max_dim));
        let size = compute_high_water_pyramid_size(have, clamped_need, clamped_cap);
        if size == have {
            return;
        }
        let mips = MIPS;
        let format = self.warmed.format();
        let chain = |label| {
            let t = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: mips,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let views = (0..mips)
                .map(|m| {
                    t.create_view(&wgpu::TextureViewDescriptor {
                        base_mip_level: m,
                        mip_level_count: Some(1),
                        ..Default::default()
                    })
                })
                .collect::<Vec<_>>();
            let all = t.create_view(&Default::default());
            (views, all)
        };
        let ((down, down_all), (up, _up_all)) =
            (chain("optical pyramid down"), chain("optical pyramid up"));
        let m = down.len();
        let down_binds = (1..m)
            .map(|k| self.level_bind(device, &down[k - 1], &self.dummy))
            .collect();
        let up_binds = (0..m.saturating_sub(1))
            .map(|k| {
                (
                    self.level_bind(device, &down[k + 1], &down[k]),
                    (k + 2 < m).then(|| self.level_bind(device, &up[k + 1], &down[k])),
                )
            })
            .collect();
        self.pyramid = Some(Pyramid {
            size,
            down,
            down_all,
            up,
            down_binds,
            up_binds,
            needs_initial_clear: true,
            down_cleared_mask: 0,
            up_cleared_mask: 0,
        });
        self.generation = self.generation.wrapping_add(1);
    }

    pub(crate) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        viewport: (u32, u32),
        requests: &[(u32, [f32; 4], f32, bool)],
    ) -> bool {
        self.prepare_with_source_rect(device, queue, [0.0, 0.0], viewport, requests)
    }

    pub(crate) fn prepare_with_source_rect(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        source_origin: [f32; 2],
        source_size: (u32, u32),
        requests: &[(u32, [f32; 4], f32, bool)],
    ) -> bool {
        self.records.clear();
        self.placed.clear();
        let (sw, sh) = source_size;
        if requests.is_empty() || sw == 0 || sh == 0 {
            return self.note_idle_frame();
        }
        let bounds = [
            source_origin[0],
            source_origin[1],
            source_origin[0] + sw as f32,
            source_origin[1] + sh as f32,
        ];

        let max_top = self.quality_tier.max_pyramid_top_level();
        let mut need = [STEP; 2];
        for &(site_index, rect, sigma, down_only) in requests {
            let Some(plan) = plan_region_for_rect_in_bounds_with_top(rect, sigma, bounds, max_top)
            else {
                continue;
            };
            for (n, s) in need.iter_mut().zip(plan.size) {
                *n = (*n).max(s);
            }
            self.placed.push((
                site_index,
                plan.levels,
                plan.share,
                plan.region,
                plan.origin,
                down_only,
            ));
        }
        if self.placed.is_empty() {
            return self.note_idle_frame();
        }
        let slots = self.ensure_capacity(device, self.placed.len());
        self.placed.truncate(slots);
        if self.placed.is_empty() {
            return self.note_idle_frame();
        }

        self.idle_frames = 0;
        let cap = [sw, sh].map(|v| (v.div_ceil(2) + STEP).next_multiple_of(STEP));
        self.ensure_pyramid(device, need, cap);
        let Some(pyramid_size) = self.pyramid.as_ref().map(|p| p.size) else {
            return false;
        };
        let extent = [
            pyramid_size[0] as f32 * 2.0,
            pyramid_size[1] as f32 * 2.0,
        ];
        let corner = source_origin;
        let held = [sw.max(1) as f32, sh.max(1) as f32];

        self.levels.clear();
        self.levels.resize(self.placed.len() * SLOTS * SLOT as usize, 0);
        for (slot, &(site_index, n, share, region, origin, down_only)) in
            self.placed.iter().enumerate()
        {
            let inside = [
                (region[0] - origin[0]) / extent[0],
                (region[1] - origin[1]) / extent[1],
                (region[2] - origin[0]) / extent[0],
                (region[3] - origin[1]) / extent[1],
            ];
            let place = [origin[0], origin[1], extent[0], extent[1]];
            for m in 0..SLOTS {
                let (lvl_region, map) = if m == MIPS as usize {
                    (
                        [
                            (region[0] - corner[0]) / held[0],
                            (region[1] - corner[1]) / held[1],
                            (region[2] - corner[0]) / held[0],
                            (region[3] - corner[1]) / held[1],
                        ],
                        [
                            extent[0] / held[0],
                            extent[1] / held[1],
                            (origin[0] - corner[0]) / held[0],
                            (origin[1] - corner[1]) / held[1],
                        ],
                    )
                } else {
                    (inside, [1.0, 1.0, 0.0, 0.0])
                };
                let level = Level {
                    w: [if m + 1 == n { share } else { 1.0 }, 0.0, 0.0, 0.0],
                    region: lvl_region,
                    map,
                    place,
                };
                let at = (slot * SLOTS + m) * SLOT as usize;
                self.levels[at..at + size_of::<Level>()]
                    .copy_from_slice(bytemuck::bytes_of(&level));
            }
            self.records.push(Record {
                site_index,
                slot,
                levels: n,
                region,
                origin,
                down_only,
            });
        }
        queue.write_buffer(&self.uniforms, 0, &self.levels);
        false
    }

    pub(crate) fn encode_for(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        backdrop: &wgpu::TextureView,
        site_index: u32,
    ) {
        let Some(rec_idx) = self.records.iter().position(|r| r.site_index == site_index) else {
            return;
        };
        let record = self.records[rec_idx];
        let first_idx = if let Some(idx) = self.first.iter().position(|(v, _)| v == backdrop) {
            idx
        } else {
            let bind = self.level_bind(device, backdrop, &self.dummy);
            self.first.push((backdrop.clone(), bind));
            self.first.len() - 1
        };
        let Some(pyramid) = self.pyramid.as_mut() else {
            return;
        };
        let first = &self.first[first_idx].1;
        let pyr_size = pyramid.size;
        let scissor = |m: usize| {
            let (x, y, r, b) = level_scissor(record.region, record.origin, pyr_size, m);
            (x, y, r - x, b - y)
        };
        let mut run = |pipeline: &wgpu::RenderPipeline,
                       dst: &wgpu::TextureView,
                       bind: &wgpu::BindGroup,
                       m: usize,
                       uniform: usize,
                       clear_attachment: bool| {
            let load = if clear_attachment {
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
            } else {
                wgpu::LoadOp::Load
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("optical backdrop blur"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: dst,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        // Freshly allocated pyramid textures run an explicit full-attachment Clear
                        // to prevent uninitialized VRAM NaNs from poisoning iGPU mip chains;
                        // subsequent frames reuse `LoadOp::Load` + padded scissor.
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let (x, y, w, h) = scissor(m);
            pass.set_scissor_rect(x, y, w, h);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(
                0,
                bind,
                &[((record.slot * SLOTS + uniform) as u64 * SLOT) as u32],
            );
            pass.draw(0..3, 0..1);
        };

        let n = record.levels;
        let force_clear = pyramid.needs_initial_clear;
        for m in 0..=n {
            let bit = 1u8 << m;
            let clear = force_clear || (pyramid.down_cleared_mask & bit) == 0;
            if m == 0 {
                run(
                    &self.warmed.down,
                    &pyramid.down[0],
                    first,
                    0,
                    MIPS as usize,
                    clear,
                );
            } else {
                run(
                    &self.warmed.down,
                    &pyramid.down[m],
                    &pyramid.down_binds[m - 1],
                    m,
                    m,
                    clear,
                );
            }
            pyramid.down_cleared_mask |= bit;
        }
        if !record.down_only {
            for m in (0..n).rev() {
                let bit = 1u8 << m;
                let clear = force_clear || (pyramid.up_cleared_mask & bit) == 0;
                let (from_down, from_up) = &pyramid.up_binds[m];
                let bind = if m + 1 == n {
                    from_down
                } else {
                    from_up.as_ref().expect("pyramid up bind")
                };
                run(&self.warmed.up, &pyramid.up[m], bind, m, m, clear);
                pyramid.up_cleared_mask |= bit;
            }
        }
        pyramid.needs_initial_clear = false;
    }
}
