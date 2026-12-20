//! Bidirectional bridge between `shell-capture` domain types, `shell-win32` window/display
//! geometry, and `shell-ui::shot` declarative view state.
//!
//! Includes dual-layer incremental annotation rendering (`AnnotationLayerSurface`) so the frozen
//! screenshot texture uploads once per display and edits only upload dirty selection sub-rects.

use std::path::PathBuf;
use std::sync::Arc;

use rune::Pixels;
use shell_capture::{
    AiApiProtocol, AiTranslatorConfig, AiVisionOcrConfig, AnnotationItem, AnnotationStyle,
    CapturedMonitor, ExportFormat, ExportOptions, LocalOcrConfig, MagnifierSample, MultiOcrConfig,
    OcrProviderKind, PpOcrConfig, RgbaBuffer, RgbaColor, SelectionRect, SnapWindowEntry,
    TranslatorKind, render_annotation_layer, resolve_snap_hierarchy,
};
use shell_ui::RgbaImage;
use shell_ui::shot::{SHOT_STROKE_WIDTHS_DIP, ShotRectDip};
use shell_win32::{NanoShotPreferences, VisibleWindowRect, find_window_rect_at_point};

const LOUPE_CELL_PX: u32 = 8;
const LOUPE_CELL_BYTES: usize = (LOUPE_CELL_PX as usize) * 4;

/// Shared callback carrying a base image, non-destructive annotation items, optional history ID,
/// and optional source application name.
pub(crate) type ShotImageWithItemsCallback =
    Arc<dyn Fn(RgbaBuffer, Vec<AnnotationItem>, Option<String>, Option<String>) + Send + Sync>;

/// Shared callback spawning a pinned screenshot at a physical origin and monitor DPI scale.
pub(crate) type ShotPinSelectionCallback =
    Arc<dyn Fn(RgbaBuffer, Vec<AnnotationItem>, Option<String>, (i32, i32), f32) + Send + Sync>;

/// Style parameter snapshot passed from `ShotSessionState` into `build_annotation_style_full`.
#[derive(Clone, Copy)]
pub(crate) struct SessionStyleParams {
    pub(crate) color_idx: usize,
    pub(crate) custom_color_rgba: [u8; 4],
    pub(crate) custom_color_active: bool,
    pub(crate) stroke_width_idx: usize,
    pub(crate) filled: bool,
    pub(crate) corner_radius: f32,
    pub(crate) arrow_style_idx: usize,
    pub(crate) line_style_idx: usize,
    pub(crate) marker_style_idx: usize,
    pub(crate) effect_strength: f32,
    pub(crate) dpi_scale: f32,
}

/// RAII guard that clears thread-local `shell-capture` annotation render caches
/// (`EFFECT_SCRATCH`, `TEXT_MASK_CACHE`, `LAYER_RENDER_CACHE`) on drop.
///
/// Bind inside persistent `submit_mta` worker closures that invoke `composite_annotations`
/// so tens of megabytes of scratch buffers are never retained across idle MTA pool threads.
pub(crate) struct RenderCacheCleanupGuard;

impl Drop for RenderCacheCleanupGuard {
    fn drop(&mut self) {
        shell_capture::clear_render_caches();
    }
}

/// Lightweight `Copy` spatial metadata snapshot for one [`CapturedMonitor`] (zero pixel copying).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MonitorGeometry {
    pub(crate) hmonitor: isize,
    pub(crate) origin_x: i32,
    pub(crate) origin_y: i32,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) scale: f32,
}

impl MonitorGeometry {
    #[inline]
    pub(crate) fn from_monitor(mon: &CapturedMonitor) -> Self {
        Self {
            hmonitor: mon.hmonitor,
            origin_x: mon.origin_x,
            origin_y: mon.origin_y,
            width: mon.width,
            height: mon.height,
            scale: mon.scale,
        }
    }

    #[inline]
    pub(crate) fn rect(self) -> SelectionRect {
        SelectionRect::new(
            self.origin_x,
            self.origin_y,
            self.origin_x.saturating_add(self.width as i32),
            self.origin_y.saturating_add(self.height as i32),
        )
    }
}

/// Snapshot extracted when committing an overlay selection to clipboard, file export, or history.
pub(crate) struct ShotExportPayload {
    pub(crate) base: RgbaBuffer,
    pub(crate) items: Vec<AnnotationItem>,
    pub(crate) selection: SelectionRect,
    pub(crate) prefs: NanoShotPreferences,
    pub(crate) history_id: Option<String>,
    pub(crate) source_app: String,
}

/// Maps the 8-swatch toolbar index (`0..8`) to [`RgbaColor`] using `RgbaColor::MACOS_PALETTE`.
#[inline]
pub(crate) const fn color_idx_to_rgba(idx: usize) -> RgbaColor {
    match idx {
        0 => RgbaColor::MACOS_PALETTE[0], // Red
        1 => RgbaColor::MACOS_PALETTE[1], // Orange
        2 => RgbaColor::MACOS_PALETTE[2], // Yellow
        3 => RgbaColor::MACOS_PALETTE[3], // Green
        4 => RgbaColor::MACOS_PALETTE[4], // Blue
        5 => RgbaColor::MACOS_PALETTE[5], // Purple
        6 => RgbaColor::MACOS_PALETTE[8], // Black / Charcoal
        _ => RgbaColor::MACOS_PALETTE[7], // White
    }
}

/// Resolves the active RGBA color (custom picker override or 8-swatch preset).
#[inline]
pub(crate) const fn resolve_active_rgba(
    color_idx: usize,
    custom_rgba: [u8; 4],
    custom_active: bool,
) -> RgbaColor {
    if custom_active {
        RgbaColor::rgba(custom_rgba[0], custom_rgba[1], custom_rgba[2], custom_rgba[3])
    } else {
        color_idx_to_rgba(color_idx)
    }
}

/// Maps stroke width dot index (`0 / 1 / 2`) to logical DIP width (`2.0 / 4.0 / 6.0`).
#[inline]
pub(crate) const fn stroke_idx_to_dip(idx: usize) -> f32 {
    match idx {
        0 => SHOT_STROKE_WIDTHS_DIP[0],
        1 => SHOT_STROKE_WIDTHS_DIP[1],
        _ => SHOT_STROKE_WIDTHS_DIP[2],
    }
}

/// Maps persisted `default_stroke_width` (`2 / 4 / 6`) to toolbar dot index (`0 / 1 / 2`).
#[inline]
pub(crate) const fn stroke_width_pref_to_idx(width: u32) -> usize {
    match width {
        ..=2 => 0,
        3..=4 => 1,
        _ => 2,
    }
}

/// Maps normalized `effect_strength` (`0.0..=1.0`) to mosaic block size (`6..=24` px).
#[inline]
pub(crate) fn effect_strength_to_mosaic_block(strength: f32) -> u32 {
    let t = strength.clamp(0.0, 1.0);
    (6.0 + t * 18.0).round() as u32
}

/// Maps normalized `effect_strength` (`0.0..=1.0`) to Gaussian blur radius (`4..=24` px).
#[inline]
pub(crate) fn effect_strength_to_blur_radius(strength: f32) -> u32 {
    let t = strength.clamp(0.0, 1.0);
    (4.0 + t * 20.0).round() as u32
}

/// Maps persisted `mosaic_block_size` (`6..=24`) to normalized `effect_strength` (`0.0..=1.0`).
#[inline]
pub(crate) fn mosaic_block_to_effect_strength(block_size: u32) -> f32 {
    let clamped = block_size.clamp(6, 24) as f32;
    ((clamped - 6.0) / 18.0).clamp(0.0, 1.0)
}

/// Maps normalized `effect_strength` (`0.0..=1.0`) to spotlight dim opacity (`0.25..=0.85`).
#[inline]
pub(crate) fn effect_strength_to_spotlight_dim(strength: f32) -> f32 {
    0.25 + strength.clamp(0.0, 1.0) * 0.60
}

/// Maps normalized `effect_strength` (`0.0..=1.0`) to magnifier zoom factor (`1.5..=4.0`).
#[inline]
pub(crate) fn effect_strength_to_magnifier_zoom(strength: f32) -> f32 {
    1.5 + strength.clamp(0.0, 1.0) * 2.5
}

/// Constructs an [`AnnotationStyle`] scaled into physical pixel space for crisp rendering on any DPI.
pub(crate) fn build_annotation_style_full(params: SessionStyleParams) -> AnnotationStyle {
    let scale = params.dpi_scale.clamp(0.5, 4.0);
    let base_stroke = stroke_idx_to_dip(params.stroke_width_idx);
    let font_dip = match params.stroke_width_idx {
        0 => 15.0,
        1 => 20.0,
        _ => 26.0,
    };
    let color = resolve_active_rgba(
        params.color_idx,
        params.custom_color_rgba,
        params.custom_color_active,
    );
    AnnotationStyle {
        color,
        stroke_width: (base_stroke * scale).max(1.5),
        filled: params.filled,
        fill_opacity: 0.24,
        font_size: (font_dip * scale).max(12.0),
        text_bubble: true,
        mosaic_block: (effect_strength_to_mosaic_block(params.effect_strength) as f32 * scale)
            .round()
            .clamp(6.0, 48.0) as u32,
        spotlight_dim: effect_strength_to_spotlight_dim(params.effect_strength),
        magnifier_zoom: effect_strength_to_magnifier_zoom(params.effect_strength),
        corner_radius: if params.corner_radius >= 900.0 {
            999.0
        } else {
            (params.corner_radius * scale).max(0.0)
        },
        arrow_style: params.arrow_style_idx.min(6) as u8,
        line_style: params.line_style_idx.min(4) as u8,
        marker_style: params.marker_style_idx.min(4) as u8,
        blur_radius: (effect_strength_to_blur_radius(params.effect_strength) as f32 * scale)
            .round()
            .clamp(3.0, 36.0) as u32,
        watermark_angle_deg: -30.0,
        watermark_spacing: (160.0 * scale).clamp(80.0, 360.0),
        watermark_opacity: 0.24,
    }
}

/// Converts [`NanoShotPreferences`] into `shell-capture` [`ExportOptions`].
pub(crate) fn export_options_from_prefs(prefs: &NanoShotPreferences) -> ExportOptions {
    let format = match prefs.image_format {
        1 => ExportFormat::Jpeg,
        2 => ExportFormat::WebP,
        _ => ExportFormat::Png,
    };
    ExportOptions {
        format,
        jpeg_quality: prefs.jpeg_quality.clamp(60, 100),
        directory: PathBuf::from(prefs.save_directory.trim()),
        file_name_template: prefs.file_name_template.clone(),
    }
}

/// Converts [`NanoShotPreferences`] into a multi-engine [`MultiOcrConfig`].
pub(crate) fn multi_ocr_config_from_prefs(prefs: &NanoShotPreferences) -> MultiOcrConfig {
    let protocol = match prefs.ai_protocol {
        1 => AiApiProtocol::Ollama,
        2 => AiApiProtocol::Anthropic,
        _ => AiApiProtocol::OpenAi,
    };
    let lang = (!prefs.ocr_language_tag.trim().is_empty()).then(|| prefs.ocr_language_tag.clone());
    MultiOcrConfig {
        provider: OcrProviderKind::from_u32(prefs.ocr_provider),
        fallback_to_windows: prefs.ocr_fallback_to_windows,
        windows_language_tag: lang,
        local: LocalOcrConfig::default(),
        pp_ocr: PpOcrConfig::default(),
        ai_vision: AiVisionOcrConfig {
            protocol,
            endpoint: prefs.ai_endpoint.clone(),
            api_key: prefs.ai_api_key.clone(),
            model: prefs.ai_model.clone(),
            ..AiVisionOcrConfig::default()
        },
    }
}

/// Converts [`NanoShotPreferences`] into translator backend + optional AI translator config.
pub(crate) fn translator_config_from_prefs(
    prefs: &NanoShotPreferences,
) -> (TranslatorKind, Option<AiTranslatorConfig>) {
    let kind = if prefs.translator_kind == 1 {
        TranslatorKind::AiChat
    } else {
        TranslatorKind::FreeWeb
    };
    let ai_cfg = if kind == TranslatorKind::AiChat && !prefs.ai_endpoint.trim().is_empty() {
        let protocol = match prefs.ai_protocol {
            1 => AiApiProtocol::Ollama,
            2 => AiApiProtocol::Anthropic,
            _ => AiApiProtocol::OpenAi,
        };
        Some(AiTranslatorConfig {
            protocol,
            endpoint: prefs.ai_endpoint.clone(),
            api_key: prefs.ai_api_key.clone(),
            model: prefs.ai_model.clone(),
        })
    } else {
        None
    };
    (kind, ai_cfg)
}

/// Creates a Rune [`Pixels`] GPU texture handle from an [`RgbaBuffer`].
pub(crate) fn rgba_buffer_to_pixels(buf: &RgbaBuffer) -> Option<Pixels> {
    if buf.is_empty() {
        return None;
    }
    Some(Pixels::from_rgba(buf.width, buf.height, buf.pixels.clone()))
}

/// Zero-copy move conversion from an owned [`RgbaBuffer`] into a Rune [`Pixels`] handle.
pub(crate) fn rgba_buffer_into_pixels(buf: RgbaBuffer) -> Option<Pixels> {
    if buf.is_empty() {
        return None;
    }
    Some(Pixels::from_rgba(buf.width, buf.height, buf.pixels))
}

/// Reusable per-monitor loupe pixel-grid GPU surface updated in place via `Pixels::update_rects`
/// so pointer moves perform zero texture recreations and zero per-frame staging allocations.
#[derive(Default)]
pub(crate) struct LoupeGridSurface {
    dim: u32,
    staging: Vec<u8>,
    pixels: Option<Pixels>,
}

impl LoupeGridSurface {
    /// Writes `sample` into the reusable staging buffer and uploads in place when dimensions match.
    pub(crate) fn update(&mut self, sample: &MagnifierSample) -> Option<Pixels> {
        let grid = sample.grid_size;
        if grid == 0 || sample.pixels.len() < (grid as usize) * (grid as usize) {
            return None;
        }
        let out_dim = grid.saturating_mul(LOUPE_CELL_PX);
        let need = (out_dim as usize)
            .saturating_mul(out_dim as usize)
            .saturating_mul(4);
        if self.dim != out_dim || self.staging.len() != need {
            self.dim = out_dim;
            self.staging = vec![0u8; need];
            self.pixels = None;
        }
        fill_loupe_grid_rgba(sample, out_dim, &mut self.staging);
        if let Some(px) = &self.pixels {
            px.update_rects(out_dim, out_dim, &self.staging, &[[0, 0, out_dim, out_dim]]);
            Some(px.clone())
        } else {
            let px = Pixels::from_rgba(out_dim, out_dim, self.staging.clone());
            self.pixels = Some(px.clone());
            Some(px)
        }
    }

    pub(crate) fn release(&mut self) {
        self.dim = 0;
        self.staging = Vec::new();
        self.pixels = None;
    }
}

/// Nearest-neighbor upscales a zoomed [`MagnifierSample`] into a crisp RGBA8 [`Pixels`] texture
/// with subtle 1px pixel-cell grid lines for the cursor loupe card.
#[allow(dead_code)]
pub(crate) fn build_loupe_grid_pixels(sample: &MagnifierSample) -> Option<Pixels> {
    let grid = sample.grid_size;
    if grid == 0 || sample.pixels.len() < (grid as usize) * (grid as usize) {
        return None;
    }
    let out_dim = grid.saturating_mul(LOUPE_CELL_PX);
    let mut out = vec![0u8; (out_dim as usize) * (out_dim as usize) * 4];
    fill_loupe_grid_rgba(sample, out_dim, &mut out);
    Some(Pixels::from_rgba(out_dim, out_dim, out))
}

fn fill_loupe_grid_rgba(sample: &MagnifierSample, out_dim: u32, out: &mut [u8]) {
    let grid = sample.grid_size as usize;
    let stride = (out_dim as usize) * 4;
    for gy in 0..grid {
        let src_row = gy * grid;
        let base_y = gy * (LOUPE_CELL_PX as usize);
        for gx in 0..grid {
            let rgba = sample.pixels[src_row + gx];
            let hairline = blend_grid_hairline(rgba);
            let mut top_row = [0u8; LOUPE_CELL_BYTES];
            let mut body_row = [0u8; LOUPE_CELL_BYTES];
            for chunk in top_row.as_chunks_mut::<4>().0 {
                *chunk = hairline;
            }
            body_row[0..4].copy_from_slice(&hairline);
            for chunk in body_row[4..].as_chunks_mut::<4>().0 {
                *chunk = rgba;
            }
            let base_x_bytes = gx * LOUPE_CELL_BYTES;
            let top_off = base_y * stride + base_x_bytes;
            out[top_off..top_off + LOUPE_CELL_BYTES].copy_from_slice(&top_row);
            for py in 1..LOUPE_CELL_PX as usize {
                let off = (base_y + py) * stride + base_x_bytes;
                out[off..off + LOUPE_CELL_BYTES].copy_from_slice(&body_row);
            }
        }
    }
}

#[inline]
fn blend_grid_hairline(rgba: [u8; 4]) -> [u8; 4] {
    let luma = (u16::from(rgba[0]) * 77 + u16::from(rgba[1]) * 150 + u16::from(rgba[2]) * 29) >> 8;
    let line: u16 = if luma > 128 { 0 } else { 255 };
    let mix = |c: u8| -> u8 { ((u16::from(c) * 220 + line * 35 + 127) / 255) as u8 };
    [mix(rgba[0]), mix(rgba[1]), mix(rgba[2]), 255]
}

/// Converts a physical virtual-desktop [`SelectionRect`] into monitor-local DIP coordinates
/// using lightweight [`MonitorGeometry`] metadata without touching pixel buffers.
pub(crate) fn selection_phys_to_geom_dip(
    sel: SelectionRect,
    mon: MonitorGeometry,
) -> Option<ShotRectDip> {
    let n = sel.normalized();
    let mrect = mon.rect();
    let ix0 = n.left.max(mrect.left);
    let iy0 = n.top.max(mrect.top);
    let ix1 = n.right.min(mrect.right);
    let iy1 = n.bottom.min(mrect.bottom);
    if ix0 >= ix1 || iy0 >= iy1 {
        return None;
    }
    let scale = mon.scale.max(0.5);
    Some(ShotRectDip::new(
        (ix0 - mon.origin_x) as f32 / scale,
        (iy0 - mon.origin_y) as f32 / scale,
        (ix1 - ix0) as f32 / scale,
        (iy1 - iy0) as f32 / scale,
    ))
}

/// Converts a physical virtual-desktop [`SelectionRect`] into monitor-local DIP coordinates.
#[inline]
pub(crate) fn selection_phys_to_monitor_dip(
    sel: SelectionRect,
    mon: &CapturedMonitor,
) -> Option<ShotRectDip> {
    selection_phys_to_geom_dip(sel, MonitorGeometry::from_monitor(mon))
}

/// Converts monitor-local DIP coordinates into virtual-desktop physical pixel coordinates.
#[inline]
pub(crate) fn monitor_dip_to_virtual_phys(
    x_dip: f32,
    y_dip: f32,
    mon: MonitorGeometry,
) -> (i32, i32) {
    let scale = mon.scale.max(0.5);
    let lx = (x_dip * scale).round() as i32;
    let ly = (y_dip * scale).round() as i32;
    (
        mon.origin_x.saturating_add(lx.clamp(0, mon.width as i32)),
        mon.origin_y.saturating_add(ly.clamp(0, mon.height as i32)),
    )
}

/// Resolved smart snap hit (either a UIA element hierarchy level or a DWM window).
pub(crate) struct ResolvedSnapHit {
    pub(crate) dip: ShotRectDip,
    pub(crate) title: String,
    pub(crate) phys: SelectionRect,
    pub(crate) is_uia: bool,
    pub(crate) level_idx: usize,
    pub(crate) level_count: usize,
}

/// Resolves the smart snap rectangle under `(vx, vy)` using DWM+UIA hierarchy when `uia_mode` is
/// enabled, or plain top-level window snapping otherwise.
pub(crate) fn resolve_snap_for_monitor(
    windows: &[VisibleWindowRect],
    uia_entries: &[SnapWindowEntry],
    vx: i32,
    vy: i32,
    uia_mode: bool,
    requested_level: usize,
    mon: MonitorGeometry,
) -> Option<ResolvedSnapHit> {
    if uia_mode && !uia_entries.is_empty()
        && let Some((win_title, hierarchy)) = resolve_snap_hierarchy(uia_entries, vx, vy, true)
        && !hierarchy.is_empty()
    {
        let idx = requested_level.min(hierarchy.len() - 1);
        let clamped = hierarchy[idx].clamp_to_bounds(mon.rect());
        if clamped.width() >= 8 && clamped.height() >= 8
            && let Some(dip) = selection_phys_to_geom_dip(clamped, mon)
        {
            let title = if !win_title.is_empty() {
                win_title
            } else {
                find_window_rect_at_point(windows, vx, vy)
                    .map(|w| w.title.clone())
                    .unwrap_or_default()
            };
            return Some(ResolvedSnapHit {
                dip,
                title,
                phys: clamped,
                is_uia: idx + 1 < hierarchy.len(),
                level_idx: idx,
                level_count: hierarchy.len(),
            });
        }
    }

    let hit = find_window_rect_at_point(windows, vx, vy)?;
    let raw = SelectionRect::new(
        hit.rect.left,
        hit.rect.top,
        hit.rect.right,
        hit.rect.bottom,
    );
    let clamped = raw.clamp_to_bounds(mon.rect());
    if clamped.width() < 8 || clamped.height() < 8 {
        return None;
    }
    let dip = selection_phys_to_geom_dip(clamped, mon)?;
    Some(ResolvedSnapHit {
        dip,
        title: hit.title.clone(),
        phys: clamped,
        is_uia: false,
        level_idx: 0,
        level_count: 1,
    })
}

/// Reusable per-monitor incremental annotation overlay surface.
#[derive(Default)]
pub(crate) struct AnnotationLayerSurface {
    width: u32,
    height: u32,
    staging: Vec<u8>,
    last_dirty_rect: Option<[u32; 4]>,
    cached_crop_rect: Option<[u32; 4]>,
    cached_crop: Option<RgbaBuffer>,
    pixels: Option<Pixels>,
}

impl AnnotationLayerSurface {
    pub(crate) fn render_for_monitor(
        &mut self,
        mon: &CapturedMonitor,
        sel_phys: SelectionRect,
        items: &[AnnotationItem],
    ) -> Option<Pixels> {
        if items.is_empty() {
            self.clear_pixels_keep_empty();
            return None;
        }
        let n = sel_phys.normalized();
        let mrect = mon.rect();
        let ix0 = n.left.max(mrect.left);
        let iy0 = n.top.max(mrect.top);
        let ix1 = n.right.min(mrect.right);
        let iy1 = n.bottom.min(mrect.bottom);
        if ix0 >= ix1 || iy0 >= iy1 {
            self.clear_pixels_keep_empty();
            return None;
        }

        let lx = (ix0 - mrect.left) as u32;
        let ly = (iy0 - mrect.top) as u32;
        let lw = (ix1 - ix0) as u32;
        let lh = (iy1 - iy0) as u32;
        let cur_rect = [lx, ly, lw, lh];
        if self.cached_crop_rect != Some(cur_rect) || self.cached_crop.is_none() {
            self.cached_crop = mon.image.crop(lx, ly, lw, lh);
            self.cached_crop_rect = self.cached_crop.as_ref().map(|_| cur_rect);
        }
        let sel_base = self.cached_crop.as_ref()?;

        let shift_x = (n.left - ix0) as f32;
        let shift_y = (n.top - iy0) as f32;
        let rendered = if shift_x.abs() > f32::EPSILON || shift_y.abs() > f32::EPSILON {
            let mut shifted = items.to_vec();
            for item in &mut shifted {
                item.translate(shift_x, shift_y);
            }
            render_annotation_layer(sel_base, &shifted)
        } else {
            render_annotation_layer(sel_base, items)
        };

        self.ensure_backing(mon.width, mon.height);
        let prev_rect = self.last_dirty_rect;
        if let Some(prev) = prev_rect {
            zero_subrect(&mut self.staging, self.width, prev);
        }
        blit_subrect(&mut self.staging, self.width, lx, ly, &rendered);
        self.last_dirty_rect = Some(cur_rect);

        if let Some(px) = &self.pixels {
            let mut dirty = Vec::with_capacity(2);
            if let Some(prev) = prev_rect {
                dirty.push(prev);
            }
            dirty.push(cur_rect);
            px.update_rects(self.width, self.height, &self.staging, &dirty);
            Some(px.clone())
        } else {
            let px = Pixels::from_rgba(self.width, self.height, self.staging.clone());
            self.pixels = Some(px.clone());
            Some(px)
        }
    }

    fn ensure_backing(&mut self, width: u32, height: u32) {
        let need = (width as usize).saturating_mul(height as usize).saturating_mul(4);
        if self.width != width || self.height != height || self.staging.len() != need {
            self.width = width;
            self.height = height;
            self.staging = vec![0u8; need];
            self.last_dirty_rect = None;
            self.pixels = None;
        }
    }

    fn clear_pixels_keep_empty(&mut self) {
        if let Some(prev) = self.last_dirty_rect.take() {
            zero_subrect(&mut self.staging, self.width, prev);
            if let Some(px) = &self.pixels {
                px.update_rects(self.width, self.height, &self.staging, &[prev]);
            }
        }
    }

    pub(crate) fn release(&mut self) {
        self.width = 0;
        self.height = 0;
        self.staging = Vec::new();
        self.last_dirty_rect = None;
        self.cached_crop_rect = None;
        self.cached_crop = None;
        self.pixels = None;
    }
}

fn zero_subrect(dst: &mut [u8], dst_w: u32, rect: [u32; 4]) {
    let [rx, ry, rw, rh] = rect;
    let stride = (dst_w as usize) * 4;
    let row_bytes = (rw as usize) * 4;
    for y in 0..rh as usize {
        let start = (ry as usize + y) * stride + (rx as usize) * 4;
        if start + row_bytes <= dst.len() {
            dst[start..start + row_bytes].fill(0);
        }
    }
}

fn blit_subrect(dst: &mut [u8], dst_w: u32, dx: u32, dy: u32, src: &RgbaBuffer) {
    let dst_stride = (dst_w as usize) * 4;
    let src_stride = (src.width as usize) * 4;
    for row in 0..src.height as usize {
        let s_off = row * src_stride;
        let d_off = (dy as usize + row) * dst_stride + (dx as usize) * 4;
        if s_off + src_stride <= src.pixels.len() && d_off + src_stride <= dst.len() {
            dst[d_off..d_off + src_stride]
                .copy_from_slice(&src.pixels[s_off..s_off + src_stride]);
        }
    }
}

/// Downscales an [`RgbaBuffer`] to a compact square-bounded [`RgbaImage`] for completion toast icons.
pub(crate) fn downscale_rgba_for_toast(src: &RgbaBuffer, max_edge: u32) -> Option<RgbaImage> {
    if src.is_empty() || max_edge == 0 {
        return None;
    }
    let scale = (max_edge as f32 / src.width.max(src.height) as f32).min(1.0);
    let tw = ((src.width as f32) * scale).round().max(1.0) as u32;
    let th = ((src.height as f32) * scale).round().max(1.0) as u32;
    let tw_usize = tw as usize;
    let th_usize = th as usize;
    let mut out = vec![0u8; tw_usize * th_usize * 4];
    let x_offsets: Vec<usize> = (0..tw)
        .map(|tx| (((u64::from(tx) * u64::from(src.width)) / u64::from(tw)) as usize) * 4)
        .collect();
    let src_stride = (src.width as usize) * 4;
    let src_bytes = &src.pixels;
    let dst_stride = tw_usize * 4;

    for ty in 0..th {
        let sy = ((u64::from(ty) * u64::from(src.height)) / u64::from(th)) as usize;
        let src_row_off = sy * src_stride;
        let dst_row = &mut out[(ty as usize) * dst_stride..(ty as usize + 1) * dst_stride];
        for (dst_px, &sx_off) in dst_row.as_chunks_mut::<4>().0.iter_mut().zip(&x_offsets) {
            let idx = src_row_off + sx_off;
            if idx + 4 <= src_bytes.len() {
                dst_px.copy_from_slice(&src_bytes[idx..idx + 4]);
            } else {
                *dst_px = [0, 0, 0, 255];
            }
        }
    }
    RgbaImage::new(tw, th, out)
}
