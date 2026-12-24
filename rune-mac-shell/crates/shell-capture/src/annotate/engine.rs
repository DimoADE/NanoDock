use std::cell::RefCell;

use tiny_skia::Pixmap;

use super::history_stack::UndoRedoStack;
use super::hit_test::{hit_test_items, hit_test_items_scaled, item_bounding_rect};
use super::render_effects::{
    apply_blur, apply_magnifier, apply_mosaic, apply_solid_redact, apply_spotlights,
};
use super::render_shapes::{
    draw_arrow, draw_ellipse, draw_freehand, draw_highlighter, draw_line, draw_polyline,
    draw_rectangle, draw_step_marker, draw_watermark, opaque_pixmap_into_rgba_buffer,
    pixmap_to_rgba_buffer, rgba_buffer_to_pixmap_with_opacity,
};
use super::render_text::draw_text_annotation;
use crate::model::{AnnotationItem, RectF, RgbaBuffer};

/// Non-destructive annotation document managing vector items, step counter, and undo/redo history.
#[derive(Debug, Clone)]
pub struct AnnotationDocument {
    items: Vec<AnnotationItem>,
    history: UndoRedoStack<Vec<AnnotationItem>>,
    next_id: u64,
    next_step_number: u32,
}

impl Default for AnnotationDocument {
    fn default() -> Self {
        Self::new()
    }
}

impl AnnotationDocument {
    #[must_use]
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            history: UndoRedoStack::default(),
            next_id: 1,
            next_step_number: 1,
        }
    }

    /// Rehydrates a document from persisted annotation nodes (e.g. from shot history).
    #[must_use]
    pub fn from_items(items: Vec<AnnotationItem>) -> Self {
        let max_id = items.iter().map(AnnotationItem::id).max().unwrap_or(0);
        let max_step = items
            .iter()
            .filter_map(|it| match it {
                AnnotationItem::StepMarker { number, .. } => Some(*number),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        Self {
            items,
            history: UndoRedoStack::default(),
            next_id: max_id.saturating_add(1).max(1),
            next_step_number: max_step.saturating_add(1).max(1),
        }
    }

    /// Appends a new annotation item, assigns a unique `id`, updates the step counter if needed,
    /// and returns the assigned `id`.
    pub fn push_item(&mut self, mut item: AnnotationItem) -> u64 {
        self.history.record_before_mutation(self.items.clone());
        let assigned_id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        item.set_id(assigned_id);

        if let AnnotationItem::StepMarker { number, .. } = &mut item {
            if *number == 0 {
                *number = self.next_step_number;
            }
            self.next_step_number = (*number).saturating_add(1).max(self.next_step_number);
        }

        self.items.push(item);
        assigned_id
    }

    /// Replaces an existing annotation item matching `updated.id()`, recording an undo snapshot.
    pub fn update_item(&mut self, updated: AnnotationItem) -> bool {
        let target_id = updated.id();
        let Some(pos) = self.items.iter().position(|it| it.id() == target_id) else {
            return false;
        };
        self.history.record_before_mutation(self.items.clone());
        self.items[pos] = updated;
        true
    }

    /// Returns a shared reference to the item matching `id`, if present.
    #[must_use]
    pub fn item_by_id(&self, id: u64) -> Option<&AnnotationItem> {
        self.items.iter().find(|it| it.id() == id)
    }

    /// Applies an in-place mutation closure `f` to the item matching `id`.
    ///
    /// Records an undo snapshot only when `f` reports a change (`true`) and the mutated item
    /// actually differs from its previous value, preventing no-op undo steps.
    pub fn mutate_item(&mut self, id: u64, f: impl FnOnce(&mut AnnotationItem) -> bool) -> bool {
        let Some(pos) = self.items.iter().position(|it| it.id() == id) else {
            return false;
        };
        let mut candidate = self.items[pos].clone();
        if !f(&mut candidate) || candidate == self.items[pos] {
            return false;
        }
        self.history.record_before_mutation(self.items.clone());
        self.items[pos] = candidate;
        true
    }

    /// Translates an existing annotation item by `(dx, dy)` in place, recording an undo snapshot.
    pub fn move_item(&mut self, id: u64, dx: f32, dy: f32) -> bool {
        let Some(pos) = self.items.iter().position(|it| it.id() == id) else {
            return false;
        };
        self.history.record_before_mutation(self.items.clone());
        self.items[pos].translate(dx, dy);
        true
    }

    /// Removes the annotation item with `id` if present.
    pub fn remove_item(&mut self, id: u64) -> Option<AnnotationItem> {
        let pos = self.items.iter().position(|it| it.id() == id)?;
        self.history.record_before_mutation(self.items.clone());
        let removed = self.items.remove(pos);
        self.recompute_step_counter();
        Some(removed)
    }

    /// Removes all items (pushing an undo snapshot when non-empty).
    pub fn clear(&mut self) {
        if self.items.is_empty() {
            return;
        }
        self.history.record_before_mutation(self.items.clone());
        self.items.clear();
        self.next_step_number = 1;
    }

    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.history.undo(self.items.clone()) else {
            return false;
        };
        self.items = prev;
        self.recompute_step_counter();
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.history.redo(self.items.clone()) else {
            return false;
        };
        self.items = next;
        self.recompute_step_counter();
        true
    }

    #[must_use]
    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    #[must_use]
    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    #[must_use]
    pub fn hit_test(&self, x: f32, y: f32) -> Option<u64> {
        hit_test_items(&self.items, x, y)
    }

    #[must_use]
    pub fn hit_test_scaled(
        &self,
        x: f32,
        y: f32,
        dpi_scale: f32,
        include_watermark: bool,
    ) -> Option<u64> {
        hit_test_items_scaled(&self.items, x, y, dpi_scale, include_watermark)
    }

    #[must_use]
    pub fn item_bounds(&self, id: u64) -> Option<RectF> {
        self.items
            .iter()
            .find(|it| it.id() == id)
            .and_then(item_bounding_rect)
    }

    #[must_use]
    pub fn items(&self) -> &[AnnotationItem] {
        &self.items
    }

    #[must_use]
    pub fn step_counter(&self) -> u32 {
        self.next_step_number
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
    }

    fn recompute_step_counter(&mut self) {
        let max_step = self
            .items
            .iter()
            .filter_map(|it| match it {
                AnnotationItem::StepMarker { number, .. } => Some(*number),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        self.next_step_number = max_step.saturating_add(1);
    }
}

#[inline]
fn is_pass1_item(item: &AnnotationItem) -> bool {
    matches!(
        item,
        AnnotationItem::Mosaic { .. }
            | AnnotationItem::Blur { .. }
            | AnnotationItem::SolidRedact { .. }
            | AnnotationItem::Spotlight { .. }
    )
}

#[inline]
fn item_samples_base(item: &AnnotationItem) -> bool {
    matches!(
        item,
        AnnotationItem::Mosaic { .. }
            | AnnotationItem::Blur { .. }
            | AnnotationItem::Magnifier { .. }
    )
}

/// Fixed-size O(1) identity + sparse-sample fingerprint of a captured base buffer.
///
/// Replaces full-bitmap byte hashing on every pointer-move repaint. Pointer/len/dims catch buffer
/// replacement immediately; the sparse sample catches in-place pixel mutation on large buffers,
/// while small buffers (tests, thumbnails) are still hashed in full because it is cheap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BaseFingerprint {
    ptr: usize,
    len: usize,
    width: u32,
    height: u32,
    sample: u64,
}

/// Buffers up to this size are fingerprinted in full; larger buffers use a sparse 64-byte sample
/// at fixed anchor offsets so the per-move cost stays constant (~sub-microsecond) for 4K+ frames.
const FULL_FINGERPRINT_MAX_BYTES: usize = 65_536;
const SPARSE_SAMPLE_BYTES: usize = 64;

fn mix_fingerprint_word(h: &mut u64, word: u64) {
    *h = (*h ^ word).wrapping_mul(0x0000_0100_0000_01B3);
}

fn sample_rgba_pixels(pixels: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64 ^ (pixels.len() as u64);
    if pixels.len() <= FULL_FINGERPRINT_MAX_BYTES {
        let (chunks, rem) = pixels.as_chunks::<8>();
        for chunk in chunks {
            mix_fingerprint_word(&mut h, u64::from_ne_bytes(*chunk));
        }
        for &b in rem {
            mix_fingerprint_word(&mut h, u64::from(b));
        }
        return h;
    }
    let len = pixels.len();
    let anchors = [
        0usize,
        len / 8,
        len / 4,
        len / 2,
        (len / 8) * 5,
        (len / 4) * 3,
        (len / 8) * 7,
        len.saturating_sub(SPARSE_SAMPLE_BYTES),
    ];
    for start in anchors {
        let end = (start + SPARSE_SAMPLE_BYTES).min(len);
        let (chunks, rem) = pixels[start..end].as_chunks::<8>();
        for chunk in chunks {
            mix_fingerprint_word(&mut h, u64::from_ne_bytes(*chunk));
        }
        for &b in rem {
            mix_fingerprint_word(&mut h, u64::from(b));
        }
    }
    h
}

fn base_fingerprint(base: &RgbaBuffer) -> BaseFingerprint {
    BaseFingerprint {
        ptr: base.pixels.as_ptr() as usize,
        len: base.pixels.len(),
        width: base.width,
        height: base.height,
        sample: sample_rgba_pixels(&base.pixels),
    }
}

fn render_pass2_items(
    pixmap: &mut Pixmap,
    source: &RgbaBuffer,
    items: &[AnnotationItem],
    on_opaque_base: bool,
) {
    // Pass 2: Magnifier loupes + all anti-aliased vector shapes & text annotations in z-order.
    for item in items {
        match item {
            AnnotationItem::Magnifier {
                center,
                radius,
                zoom,
                source_offset,
                ..
            } => apply_magnifier(pixmap, source, *center, *radius, *zoom, *source_offset),
            AnnotationItem::Highlighter { points, style, .. } => {
                draw_highlighter(pixmap, points, style, on_opaque_base);
            }
            AnnotationItem::Arrow {
                start, end, style, ..
            } => draw_arrow(pixmap, *start, *end, style),
            AnnotationItem::Polyline { points, style, .. } => {
                draw_polyline(pixmap, points, style);
            }
            AnnotationItem::Freehand { points, style, .. } => {
                draw_freehand(pixmap, points, style);
            }
            AnnotationItem::Line {
                start, end, style, ..
            } => draw_line(pixmap, *start, *end, style),
            AnnotationItem::Rectangle { rect, style, .. } => {
                draw_rectangle(pixmap, *rect, style);
            }
            AnnotationItem::Ellipse { rect, style, .. } => {
                draw_ellipse(pixmap, *rect, style);
            }
            AnnotationItem::StepMarker {
                center,
                number,
                style,
                ..
            } => draw_step_marker(pixmap, *center, *number, style),
            AnnotationItem::Text {
                origin,
                content,
                style,
                ..
            } => draw_text_annotation(pixmap, *origin, content, style),
            AnnotationItem::Watermark {
                text,
                offset,
                style,
                ..
            } => draw_watermark(pixmap, text, *offset, style),
            AnnotationItem::Spotlight { .. }
            | AnnotationItem::Mosaic { .. }
            | AnnotationItem::Blur { .. }
            | AnnotationItem::SolidRedact { .. } => {}
        }
    }
}

fn render_items_into_pixmap(
    pixmap: &mut Pixmap,
    source: &RgbaBuffer,
    items: &[AnnotationItem],
    on_opaque_base: bool,
) {
    // Pass 1: Privacy effects & Spotlight veil so vector callouts remain sharp on top.
    for item in items {
        match item {
            AnnotationItem::Mosaic {
                rect, block_size, ..
            } => apply_mosaic(pixmap, source, *rect, *block_size),
            AnnotationItem::Blur { rect, radius, .. } => apply_blur(pixmap, source, *rect, *radius),
            AnnotationItem::SolidRedact { rect, color, .. } => {
                apply_solid_redact(pixmap, *rect, *color)
            }
            _ => {}
        }
    }

    apply_spotlights(pixmap, items);
    render_pass2_items(pixmap, source, items, on_opaque_base);
}

#[derive(Default)]
struct LayerRenderCache {
    static_pixmap: Option<Pixmap>,
    work_pixmap: Option<Pixmap>,
    cached_items: Vec<AnnotationItem>,
    cached_width: u32,
    cached_height: u32,
    cached_base_fp: Option<BaseFingerprint>,
}

impl LayerRenderCache {
    fn ensure_pixmap(slot: &mut Option<Pixmap>, width: u32, height: u32) -> Option<&mut Pixmap> {
        let needs_alloc = slot
            .as_ref()
            .is_none_or(|p| p.width() != width || p.height() != height);
        if needs_alloc {
            *slot = Pixmap::new(width, height);
        }
        slot.as_mut()
    }

    fn base_matches(&self, base: &RgbaBuffer) -> bool {
        if self.cached_width != base.width || self.cached_height != base.height {
            return false;
        }
        match self.cached_base_fp {
            None => true,
            Some(expected) => base_fingerprint(base) == expected,
        }
    }

    fn render(&mut self, base: &RgbaBuffer, items: &[AnnotationItem]) -> Option<RgbaBuffer> {
        let w = base.width;
        let h = base.height;

        if self.static_pixmap.is_some() && self.base_matches(base) {
            if self.cached_items.as_slice() == items {
                return self.static_pixmap.as_ref().map(pixmap_to_rgba_buffer);
            }
            let prefix_len = self.cached_items.len();
            if prefix_len > 0
                && items.len() > prefix_len
                && items[..prefix_len] == self.cached_items[..]
                && items[prefix_len..].iter().all(|it| !is_pass1_item(it))
            {
                let static_data = self.static_pixmap.as_ref()?.data();
                let work = Self::ensure_pixmap(&mut self.work_pixmap, w, h)?;
                work.data_mut().copy_from_slice(static_data);
                render_pass2_items(work, base, &items[prefix_len..], false);
                return Some(pixmap_to_rgba_buffer(work));
            }
        }

        // Cache miss: when drawing a live Pass-2 preview on top of committed items, snapshot the
        // static prefix `items[..len-1]` so subsequent pointer-move frames only rasterize the tail.
        let split_live_tail = items.len() >= 2 && !is_pass1_item(&items[items.len() - 1]);
        let static_slice = if split_live_tail {
            &items[..items.len() - 1]
        } else {
            items
        };

        let static_px = Self::ensure_pixmap(&mut self.static_pixmap, w, h)?;
        static_px.data_mut().fill(0);
        render_items_into_pixmap(static_px, base, static_slice, false);

        self.cached_items.clear();
        self.cached_items.extend_from_slice(static_slice);
        self.cached_width = w;
        self.cached_height = h;
        self.cached_base_fp = static_slice
            .iter()
            .any(item_samples_base)
            .then(|| base_fingerprint(base));

        if split_live_tail {
            let static_data = self.static_pixmap.as_ref()?.data();
            let work = Self::ensure_pixmap(&mut self.work_pixmap, w, h)?;
            work.data_mut().copy_from_slice(static_data);
            render_pass2_items(work, base, &items[items.len() - 1..], false);
            Some(pixmap_to_rgba_buffer(work))
        } else {
            self.static_pixmap.as_ref().map(pixmap_to_rgba_buffer)
        }
    }
}

thread_local! {
    static LAYER_RENDER_CACHE: RefCell<LayerRenderCache> = RefCell::new(LayerRenderCache::default());
}

/// Releases every thread-local annotation render cache owned by the calling thread: the cached
/// static/work pixmaps (tens of MB for 4K captures), the cached text glyph alpha masks, and the
/// effect scratch buffers. Call when closing the annotation editor / pin window or under memory
/// pressure. Additive helper; all rendering functions remain unchanged.
pub fn clear_render_caches() {
    LAYER_RENDER_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        cache.static_pixmap = None;
        cache.work_pixmap = None;
        cache.cached_items = Vec::new();
        cache.cached_width = 0;
        cache.cached_height = 0;
        cache.cached_base_fp = None;
    });
    super::render_text::clear_text_mask_cache();
    super::render_effects::clear_effect_scratch_caches();
}

/// Composites all non-destructive annotations onto a copy of `base` and returns the final RGBA image.
#[must_use]
pub fn composite_annotations(base: &RgbaBuffer, items: &[AnnotationItem]) -> RgbaBuffer {
    if base.is_empty() || items.is_empty() {
        return base.clone();
    }
    let Some((mut pixmap, all_opaque)) = rgba_buffer_to_pixmap_with_opacity(base) else {
        return base.clone();
    };
    render_items_into_pixmap(&mut pixmap, base, items, true);
    if all_opaque {
        opaque_pixmap_into_rgba_buffer(pixmap)
    } else {
        pixmap_to_rgba_buffer(&pixmap)
    }
}

/// Renders only the transparent annotation overlay layer (sampling `base` for Mosaic/Magnifier),
/// allowing UI surfaces to keep the captured base image static and re-upload only annotations.
#[must_use]
pub fn render_annotation_layer(base: &RgbaBuffer, items: &[AnnotationItem]) -> RgbaBuffer {
    if base.is_empty() || items.is_empty() {
        return RgbaBuffer::new_filled(base.width, base.height, [0, 0, 0, 0]);
    }
    LAYER_RENDER_CACHE
        .with(|cache| cache.borrow_mut().render(base, items))
        .unwrap_or_else(|| RgbaBuffer::new_filled(base.width, base.height, [0, 0, 0, 0]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AnnotationStyle, PointF, RectF, RgbaColor};

    fn render_layer_uncached(base: &RgbaBuffer, items: &[AnnotationItem]) -> RgbaBuffer {
        let mut pixmap = Pixmap::new(base.width, base.height).unwrap();
        render_items_into_pixmap(&mut pixmap, base, items, false);
        pixmap_to_rgba_buffer(&pixmap)
    }

    #[test]
    fn cached_annotation_layer_matches_uncached_across_live_edits_and_base_changes() {
        let mut base = RgbaBuffer::new_filled(128, 96, [240, 220, 200, 255]);
        for y in 10..40 {
            for x in 10..40 {
                base.set_pixel(x, y, [(x * 6) as u8, (y * 5) as u8, 120, 255]);
            }
        }

        let blur = AnnotationItem::Blur {
            id: 1,
            rect: RectF::new(8.0, 8.0, 36.0, 36.0),
            radius: 6,
        };
        let rect = AnnotationItem::Rectangle {
            id: 2,
            rect: RectF::new(50.0, 12.0, 40.0, 30.0),
            style: AnnotationStyle::default(),
        };
        let arrow_a = AnnotationItem::Arrow {
            id: 3,
            start: PointF::new(10.0, 60.0),
            end: PointF::new(80.0, 70.0),
            style: AnnotationStyle::default(),
        };
        let arrow_b = AnnotationItem::Arrow {
            id: 3,
            start: PointF::new(10.0, 60.0),
            end: PointF::new(110.0, 85.0),
            style: AnnotationStyle::default(),
        };
        let spotlight = AnnotationItem::Spotlight {
            id: 4,
            rect: RectF::new(20.0, 20.0, 50.0, 40.0),
            dim_opacity: 0.5,
        };

        // Sequence: static commit -> live arrow move -> another move -> exact repeat -> Pass-1 append.
        let sequences = [
            vec![blur.clone()],
            vec![blur.clone(), rect.clone(), arrow_a.clone()],
            vec![blur.clone(), rect.clone(), arrow_b.clone()],
            vec![blur.clone(), rect.clone(), arrow_b.clone()],
            vec![blur.clone(), rect.clone(), arrow_b.clone(), spotlight],
        ];
        for items in &sequences {
            let cached = render_annotation_layer(&base, items);
            let reference = render_layer_uncached(&base, items);
            assert_eq!(cached, reference);
        }

        // Mutating base pixels must invalidate cached Blur/Mosaic/Magnifier snapshots.
        base.set_pixel(20, 20, [10, 250, 30, 255]);
        let items = vec![blur, rect, arrow_b];
        assert_eq!(
            render_annotation_layer(&base, &items),
            render_layer_uncached(&base, &items)
        );
    }

    #[test]
    fn opaque_fast_path_matches_full_unpremul_for_all_annotation_types() {
        let mut base = RgbaBuffer::new_filled(160, 120, [200, 180, 160, 255]);
        for y in 0..60 {
            for x in 0..80 {
                base.set_pixel(x, y, [(x * 3) as u8, (y * 4) as u8, 90, 255]);
            }
        }
        let items = vec![
            AnnotationItem::Mosaic {
                id: 1,
                rect: RectF::new(5.0, 5.0, 30.0, 30.0),
                block_size: 6,
            },
            AnnotationItem::Blur {
                id: 2,
                rect: RectF::new(40.0, 5.0, 30.0, 30.0),
                radius: 4,
            },
            AnnotationItem::SolidRedact {
                id: 3,
                rect: RectF::new(5.0, 40.0, 24.0, 20.0),
                color: RgbaColor::BLACK,
            },
            AnnotationItem::Spotlight {
                id: 4,
                rect: RectF::new(10.0, 10.0, 90.0, 80.0),
                dim_opacity: 0.5,
            },
            AnnotationItem::Highlighter {
                id: 5,
                points: vec![PointF::new(15.0, 75.0), PointF::new(120.0, 75.0)],
                style: AnnotationStyle {
                    color: RgbaColor::MACOS_YELLOW,
                    ..Default::default()
                },
            },
            AnnotationItem::Magnifier {
                id: 6,
                center: PointF::new(125.0, 40.0),
                radius: 18.0,
                zoom: 2.0,
                source_offset: PointF::new(-80.0, -10.0),
            },
            AnnotationItem::Watermark {
                id: 7,
                text: "DEMO".to_string(),
                offset: PointF::new(10.0, 10.0),
                style: AnnotationStyle::default(),
            },
            AnnotationItem::Text {
                id: 8,
                origin: PointF::new(20.0, 90.0),
                content: "Opaque Check".to_string(),
                style: AnnotationStyle::default(),
            },
        ];

        let fast = composite_annotations(&base, &items);
        let (mut ref_pm, _) = rgba_buffer_to_pixmap_with_opacity(&base).unwrap();
        render_items_into_pixmap(&mut ref_pm, &base, &items, true);
        let slow = pixmap_to_rgba_buffer(&ref_pm);

        assert!(fast.pixels.as_chunks::<4>().0.iter().all(|px| px[3] == 255));
        assert_eq!(fast, slow);
    }

    #[test]
    fn mutate_item_records_undo_only_on_actual_change_and_supports_redo() {
        let mut doc = AnnotationDocument::new();
        let id = doc.push_item(AnnotationItem::Rectangle {
            id: 0,
            rect: RectF::new(10.0, 10.0, 80.0, 50.0),
            style: AnnotationStyle::default(),
        });
        doc.clear_history();

        // No-op mutation (same color) must not push an undo snapshot.
        assert!(!doc.mutate_item(id, |it| it.set_primary_color(RgbaColor::MACOS_RED)));
        assert!(!doc.can_undo());

        // Real mutations push undo snapshots and round-trip via undo/redo.
        assert!(doc.mutate_item(id, |it| it.set_primary_color(RgbaColor::MACOS_GREEN)));
        assert!(doc.mutate_item(id, |it| it.set_filled(true)));
        assert_eq!(
            doc.item_by_id(id).and_then(AnnotationItem::primary_color),
            Some(RgbaColor::MACOS_GREEN)
        );
        assert!(doc.item_by_id(id).and_then(AnnotationItem::style).unwrap().filled);

        assert!(doc.undo());
        assert!(!doc.item_by_id(id).and_then(AnnotationItem::style).unwrap().filled);
        assert_eq!(
            doc.item_by_id(id).and_then(AnnotationItem::primary_color),
            Some(RgbaColor::MACOS_GREEN)
        );

        assert!(doc.undo());
        assert_eq!(
            doc.item_by_id(id).and_then(AnnotationItem::primary_color),
            Some(RgbaColor::MACOS_RED)
        );

        assert!(doc.redo());
        assert!(doc.redo());
        assert_eq!(
            doc.item_by_id(id).and_then(AnnotationItem::primary_color),
            Some(RgbaColor::MACOS_GREEN)
        );
        assert!(doc.item_by_id(id).and_then(AnnotationItem::style).unwrap().filled);
        assert!(!doc.mutate_item(999, |it| it.set_filled(false)));
    }
}
