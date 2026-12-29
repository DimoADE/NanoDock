//! Virtualized Photos Wall Masonry View with Chronological Grouping, Zoom Controls, and
//! Year/Month Interactive Timeline Scrubber (`QL-P2-02`).

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use macos_kit::MacTheme;
use macos_kit::icons::MacIcon;
use macos_kit::materials::{
    ShadowElevation, apply_elevation_shadow_level, apply_liquid_glass_with_spec,
};
use macos_kit::tokens::{GlassTier, MacTextStyleExt};
use rune::{
    Color, El, Pixels, ScrollPos, ScrollSpec, SurfaceFit, TextStyle, Tx, WheelEvent, col, el, icon,
    row, spacer, text,
};

use shell_ui::UiLocale;
use shell_ui::colors::FilesColors;
use shell_ui::i18n::files::{FilesStrings, files_strings};

use super::action::{FilesAction, FilesNavAction, FilesSelectionAction, FilesViewAction};
use super::model::{FilesEntryIconKind, FilesTabState};
use super::state::NanoFilesState;

/// Minimum target row height in DIPs for the Photos Wall zoom controls.
pub const PHOTOS_MIN_ROW_HEIGHT_DIP: f32 = 96.0;
/// Default target row height in DIPs for balanced masonry density.
pub const PHOTOS_DEFAULT_ROW_HEIGHT_DIP: f32 = 168.0;
/// Maximum target row height in DIPs for large hero gallery inspection.
pub const PHOTOS_MAX_ROW_HEIGHT_DIP: f32 = 320.0;
/// Single zoom step increment in DIPs.
pub const PHOTOS_ZOOM_STEP_DIP: f32 = 28.0;
/// Default inter-tile gap in DIPs.
pub const PHOTOS_DEFAULT_GAP_DIP: f32 = 8.0;

const PHOTOS_PAD_DIP: f32 = 14.0;
const PHOTOS_SCRUBBER_RESERVE_DIP: f32 = 76.0;
const BAND_HEADER_H_DIP: f32 = 30.0;
const BAND_HEADER_GAP_DIP: f32 = 8.0;
const BAND_BOTTOM_GAP_DIP: f32 = 18.0;
const VIRTUAL_OVERSCAN_DIP: f32 = 400.0;
const MIN_ASPECT_RATIO: f32 = 0.45;
const MAX_ASPECT_RATIO: f32 = 2.6;
const DEFAULT_ASPECT_RATIO: f32 = 4.0 / 3.0;
const TILE_RADIUS_DIP: f32 = 8.0;
const MAX_SCRUBBER_MARKS: usize = 14;

/// Single media entry rendered inside the Photos Wall masonry gallery.
#[derive(Clone, Debug)]
pub struct PhotoWallItem {
    pub id: String,
    pub path: String,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub taken_unix_secs: Option<i64>,
    pub modified_unix_secs: i64,
    pub exif_summary: Option<String>,
    pub selected: bool,
    pub thumbnail: Option<Pixels>,
}

/// Chronological `YYYY-MM` (or unknown-date) band containing justified masonry rows.
#[derive(Clone, Debug, PartialEq)]
pub struct PhotoGroupBand {
    pub label: String,
    pub year: i32,
    pub month: u32,
    pub rows: Vec<PhotoMasonryRow>,
}

/// Single justified row inside a [`PhotoGroupBand`].
#[derive(Clone, Debug, PartialEq)]
pub struct PhotoMasonryRow {
    pub height_dip: f32,
    pub tiles: Vec<PhotoMasonryTile>,
}

/// Positioned photo tile referencing an index in the input `items` slice.
#[derive(Clone, Debug, PartialEq)]
pub struct PhotoMasonryTile {
    pub item_index: usize,
    pub width_dip: f32,
    pub height_dip: f32,
}

/// Interactive Year/Month ruler mark aligned with a band's vertical scroll offset.
#[derive(Clone, Debug, PartialEq)]
pub struct PhotoTimelineMark {
    pub label: String,
    pub year: i32,
    pub y_offset_dip: f32,
    pub item_count: usize,
}

/// Semantic user interaction events emitted by [`build_photos_wall_view`].
#[derive(Clone, Debug, PartialEq)]
pub enum PhotosWallEvent {
    Select(String),
    Open(String),
    QuickLook(String),
    JumpToOffset(f32),
    SetZoom(f32),
}

struct PhotosRenderCtx<'a> {
    s: &'a FilesStrings,
    theme: &'a MacTheme,
    colors: &'a FilesColors,
}

/// Clamps a target masonry row height to the supported zoom range.
#[must_use]
pub fn clamp_photo_row_height(row_h: f32) -> f32 {
    if !row_h.is_finite() {
        return PHOTOS_DEFAULT_ROW_HEIGHT_DIP;
    }
    row_h.clamp(PHOTOS_MIN_ROW_HEIGHT_DIP, PHOTOS_MAX_ROW_HEIGHT_DIP)
}

/// Adjusts the target masonry row height by `delta_steps` discrete zoom steps.
#[must_use]
pub fn step_photo_zoom(current_row_h: f32, delta_steps: i32) -> f32 {
    clamp_photo_row_height(clamp_photo_row_height(current_row_h) + (delta_steps as f32) * PHOTOS_ZOOM_STEP_DIP)
}

/// Converts a masonry target row height into a rounded human-readable zoom percentage.
#[must_use]
pub fn photo_zoom_percent(row_h: f32) -> u32 {
    ((clamp_photo_row_height(row_h) / PHOTOS_DEFAULT_ROW_HEIGHT_DIP) * 100.0).round() as u32
}

/// Converts Unix seconds (UTC) to `(year, month)` via civil-from-days arithmetic.
fn unix_secs_to_year_month(unix_secs: i64) -> (i32, u32) {
    if unix_secs <= 0 {
        return (0, 0);
    }
    let days = unix_secs.div_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        year += 1;
    }
    (year as i32, month as u32)
}

fn clamped_item_aspect(item: &PhotoWallItem) -> f32 {
    if item.width == 0 || item.height == 0 {
        return DEFAULT_ASPECT_RATIO;
    }
    (item.width as f32 / item.height as f32).clamp(MIN_ASPECT_RATIO, MAX_ASPECT_RATIO)
}

fn finalize_masonry_row(pending: &[(usize, f32)], row_h: f32) -> PhotoMasonryRow {
    let tiles = pending
        .iter()
        .map(|&(item_index, aspect)| PhotoMasonryTile {
            item_index,
            width_dip: (aspect * row_h).max(24.0),
            height_dip: row_h,
        })
        .collect();
    PhotoMasonryRow { height_dip: row_h, tiles }
}

fn pack_band_rows(
    indices: &[usize],
    items: &[PhotoWallItem],
    usable_w: f32,
    target_row_h: f32,
    gap: f32,
) -> Vec<PhotoMasonryRow> {
    let mut rows = Vec::new();
    let mut pending: Vec<(usize, f32)> = Vec::new();
    let mut aspect_sum = 0.0_f32;

    for &idx in indices {
        let aspect = clamped_item_aspect(&items[idx]);
        pending.push((idx, aspect));
        aspect_sum += aspect;
        let gaps_w = gap * (pending.len().saturating_sub(1) as f32);
        if aspect_sum * target_row_h + gaps_w >= usable_w {
            let avail_w = (usable_w - gaps_w).max(48.0);
            let row_h = (avail_w / aspect_sum).clamp(target_row_h * 0.62, target_row_h * 1.48);
            rows.push(finalize_masonry_row(&pending, row_h));
            pending.clear();
            aspect_sum = 0.0;
        }
    }

    if !pending.is_empty() {
        let gaps_w = gap * (pending.len().saturating_sub(1) as f32);
        let row_h = if aspect_sum * target_row_h + gaps_w >= usable_w * 0.72 {
            let avail_w = (usable_w - gaps_w).max(48.0);
            (avail_w / aspect_sum).clamp(target_row_h * 0.72, target_row_h * 1.25)
        } else {
            target_row_h
        };
        rows.push(finalize_masonry_row(&pending, row_h));
    }
    rows
}

fn compute_band_height(band: &PhotoGroupBand, gap: f32) -> f32 {
    let rows_h: f32 = band.rows.iter().map(|r| r.height_dip).sum();
    let row_gaps = gap * (band.rows.len().saturating_sub(1) as f32);
    BAND_HEADER_H_DIP + BAND_HEADER_GAP_DIP + rows_h + row_gaps + BAND_BOTTOM_GAP_DIP
}

/// Groups `items` chronologically descending by `YYYY-MM`, preserves every photo's original aspect
/// ratio (clamped `0.45..=2.6`) with zero cropping, justifies each row to fill `viewport_w`, and
/// returns `(bands, timeline_marks, total_content_height_dip)`.
#[must_use]
pub fn compute_masonry_bands(
    items: &[PhotoWallItem],
    viewport_w: f32,
    target_row_h: f32,
    gap: f32,
    unknown_date_label: &str,
) -> (Vec<PhotoGroupBand>, Vec<PhotoTimelineMark>, f32) {
    if items.is_empty() {
        return (Vec::new(), Vec::new(), 0.0);
    }

    let safe_row_h = clamp_photo_row_height(target_row_h);
    let safe_gap = gap.clamp(2.0, 24.0);
    let usable_w = (viewport_w - PHOTOS_PAD_DIP * 2.0 - PHOTOS_SCRUBBER_RESERVE_DIP).max(180.0);

    let mut ordered: Vec<(usize, i64, (i32, u32))> = items
        .iter()
        .enumerate()
        .map(|(idx, item)| {
            let ts = item.taken_unix_secs.unwrap_or(item.modified_unix_secs);
            (idx, ts, unix_secs_to_year_month(ts))
        })
        .collect();
    ordered.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let mut bands = Vec::new();
    let mut marks = Vec::new();
    let mut y_cursor = PHOTOS_PAD_DIP;
    let mut cursor = 0usize;

    while cursor < ordered.len() {
        let (year, month) = ordered[cursor].2;
        let mut group_indices = Vec::new();
        while cursor < ordered.len() && ordered[cursor].2 == (year, month) {
            group_indices.push(ordered[cursor].0);
            cursor += 1;
        }
        let label = if year == 0 && month == 0 {
            unknown_date_label.to_owned()
        } else {
            format!("{year:04}-{month:02}")
        };
        let item_count = group_indices.len();
        let rows = pack_band_rows(&group_indices, items, usable_w, safe_row_h, safe_gap);
        let band = PhotoGroupBand { label: label.clone(), year, month, rows };
        let band_h = compute_band_height(&band, safe_gap);
        marks.push(PhotoTimelineMark { label, year, y_offset_dip: y_cursor, item_count });
        y_cursor += band_h;
        bands.push(band);
    }

    (bands, marks, y_cursor + PHOTOS_PAD_DIP)
}

/// Computes the visible band slice `[start..end)` and exact `(top_spacer_dip, bottom_spacer_dip)`
/// heights for the virtualized window `[scroll_y - 400 .. scroll_y + viewport_h + 400]`.
#[must_use]
pub fn compute_visible_band_range(
    band_spans: &[(f32, f32)],
    scroll_y: f32,
    viewport_h: f32,
) -> (usize, usize, f32, f32) {
    if band_spans.is_empty() {
        return (0, 0, 0.0, 0.0);
    }
    let min_y = (scroll_y - VIRTUAL_OVERSCAN_DIP).max(0.0);
    let max_y = scroll_y.max(0.0) + viewport_h.max(1.0) + VIRTUAL_OVERSCAN_DIP;

    let mut start = band_spans.len();
    let mut end = 0usize;
    for (idx, &(top, height)) in band_spans.iter().enumerate() {
        if top + height >= min_y && top <= max_y {
            start = start.min(idx);
            end = idx + 1;
        }
    }
    if start >= end {
        let clamped = band_spans
            .iter()
            .position(|&(top, h)| top + h >= scroll_y.max(0.0))
            .unwrap_or(band_spans.len().saturating_sub(1));
        start = clamped;
        end = clamped + 1;
    }

    let top_spacer: f32 = band_spans[..start].iter().map(|&(_, h)| h).sum();
    let bottom_spacer: f32 = band_spans[end..].iter().map(|&(_, h)| h).sum();
    (start, end, top_spacer, bottom_spacer)
}

/// Builds the virtualized Photos Wall Masonry gallery with chronological band headers,
/// interactive right-side Year/Month timeline scrubber, and compact zoom control pill.
#[allow(clippy::too_many_arguments)]
pub fn build_photos_wall_view<S, F>(
    items: &[PhotoWallItem],
    scroll_y: f32,
    viewport_w: f32,
    viewport_h: f32,
    target_row_h: f32,
    theme: &MacTheme,
    colors: &FilesColors,
    locale: UiLocale,
    on_event: F,
) -> El
where
    S: 'static,
    F: Fn(&mut S, PhotosWallEvent) + Clone + 'static,
{
    build_photos_wall_inner(
        items,
        scroll_y,
        viewport_w,
        viewport_h,
        target_row_h,
        theme,
        colors,
        locale,
        None,
        on_event,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_photos_wall_inner<S, F>(
    items: &[PhotoWallItem],
    scroll_y: f32,
    viewport_w: f32,
    viewport_h: f32,
    target_row_h: f32,
    theme: &MacTheme,
    colors: &FilesColors,
    locale: UiLocale,
    on_scroll: Option<Arc<dyn Fn(f32) + Send + Sync>>,
    on_event: F,
) -> El
where
    S: 'static,
    F: Fn(&mut S, PhotosWallEvent) + Clone + 'static,
{
    let s = files_strings(locale);
    let ctx = PhotosRenderCtx { s, theme, colors };
    if items.is_empty() {
        return build_photos_empty_state(&ctx);
    }

    let safe_row_h = clamp_photo_row_height(target_row_h);
    let (bands, marks, _total_h) = compute_masonry_bands(
        items, viewport_w, safe_row_h, PHOTOS_DEFAULT_GAP_DIP, s.photos_unknown_date,
    );
    let band_spans: Vec<(f32, f32)> = bands
        .iter()
        .zip(marks.iter())
        .map(|(b, m)| (m.y_offset_dip, compute_band_height(b, PHOTOS_DEFAULT_GAP_DIP)))
        .collect();
    let (vis_start, vis_end, top_spacer_h, bottom_spacer_h) =
        compute_visible_band_range(&band_spans, scroll_y, viewport_h);

    let mut content = col()
        .key("nanofiles-photos-bands").w_full()
        .pt(PHOTOS_PAD_DIP).pb(PHOTOS_PAD_DIP)
        .pl(PHOTOS_PAD_DIP).pr(PHOTOS_PAD_DIP + PHOTOS_SCRUBBER_RESERVE_DIP);

    if top_spacer_h > 0.0 {
        content = content.child(el().key("nanofiles-photos-vtop").w_full().h(top_spacer_h).a11y_hidden());
    }
    for (offset, band) in bands[vis_start..vis_end].iter().enumerate() {
        let band_idx = vis_start + offset;
        content = content.child(build_photo_group_band(
            band_idx, band, marks[band_idx].item_count, items, &ctx, on_event.clone(),
        ));
    }
    if bottom_spacer_h > 0.0 {
        content = content.child(el().key("nanofiles-photos-vbot").w_full().h(bottom_spacer_h).a11y_hidden());
    }

    let mut scroll_canvas = col()
        .key("nanofiles-photos-scroll").w_full().h_full()
        .fill(colors.content_bg).scroll(ScrollSpec::default()).child(content);
    if let Some(scroll_cb) = on_scroll {
        let mark_offsets: Vec<f32> = sample_timeline_marks(&marks)
            .into_iter()
            .map(|m| m.y_offset_dip)
            .collect();
        let init_mark = mark_offsets
            .iter()
            .rposition(|&y| y <= scroll_y + 40.0)
            .unwrap_or(0);
        let last_state = Arc::new(Mutex::new((vis_start, vis_end, init_mark, scroll_y)));
        let vp_h = viewport_h.max(1.0);
        scroll_canvas = scroll_canvas.on_scroll_offset(move |pos: ScrollPos| {
            let offset_y = pos.offset[1].max(0.0);
            let (ns, ne, _, _) = compute_visible_band_range(&band_spans, offset_y, vp_h);
            let next_mark = mark_offsets
                .iter()
                .rposition(|&y| y <= offset_y + 40.0)
                .unwrap_or(0);
            let mut prev = last_state.lock().unwrap_or_else(|e| e.into_inner());
            let band_changed = prev.0 != ns || prev.1 != ne;
            let mark_changed = prev.2 != next_mark;
            let moved_far = (offset_y - prev.3).abs() >= 32.0 || (offset_y == 0.0 && prev.3 > 0.0);
            if band_changed || mark_changed || moved_far {
                *prev = (ns, ne, next_mark, offset_y);
                scroll_cb(offset_y);
            }
        });
    }
    let zoom_pill = build_zoom_control_pill(safe_row_h, &ctx, on_event.clone())
        .pin(None, Some(10.0), Some(12.0), None);
    let scrubber = build_timeline_scrubber(&marks, scroll_y, &ctx, on_event)
        .pin(None, Some(48.0), Some(10.0), None);

    el().key("nanofiles-photos-wall").role("region").label(s.view_photos)
        .w_full().grow(1.0).min_h(0.0).fill(colors.content_bg)
        .child(scroll_canvas).child(zoom_pill).child(scrubber)
}

fn build_photos_empty_state(ctx: &PhotosRenderCtx<'_>) -> El {
    let palette = ctx.theme.palette();
    col()
        .key("nanofiles-photos-empty").w_full().grow(1.0).min_h(0.0).center().gap(10.0)
        .fill(ctx.colors.content_bg)
        .child(icon(&MacIcon::PHOTO, 36.0).color(palette.label_quaternary).a11y_hidden())
        .child(text(ctx.s.photos_empty).font(TextStyle::new(13.0, 500.0)).color(palette.label_tertiary))
}

fn build_photo_group_band<S, F>(
    band_idx: usize,
    band: &PhotoGroupBand,
    item_count: usize,
    items: &[PhotoWallItem],
    ctx: &PhotosRenderCtx<'_>,
    on_event: F,
) -> El
where
    S: 'static,
    F: Fn(&mut S, PhotosWallEvent) + Clone + 'static,
{
    let palette = ctx.theme.palette();
    let header = row()
        .key(format!("nanofiles-photos-band-hdr-{band_idx}"))
        .w_full().h(BAND_HEADER_H_DIP).gap(8.0).center_y()
        .child(text(&band.label).font(TextStyle::new(14.5, 650.0).tabular_nums()).color(palette.label_primary))
        .child(
            row().h(18.0).px(7.0).radius(9.0).center().fill(ctx.colors.status_pill_bg).child(
                text(format!("{item_count} {}", ctx.s.items_unit))
                    .font(TextStyle::new(10.5, 560.0).tabular_nums())
                    .color(ctx.theme.accent_color()),
            ),
        )
        .child(spacer());

    let mut rows_col = col().w_full().gap(PHOTOS_DEFAULT_GAP_DIP);
    for (row_idx, masonry_row) in band.rows.iter().enumerate() {
        let mut r = row()
            .key(format!("nanofiles-photos-row-{band_idx}-{row_idx}"))
            .w_full().h(masonry_row.height_dip).gap(PHOTOS_DEFAULT_GAP_DIP);
        for tile in &masonry_row.tiles {
            r = r.child(build_photo_tile(&items[tile.item_index], tile, ctx, on_event.clone()));
        }
        rows_col = rows_col.child(r);
    }

    col()
        .key(format!("nanofiles-photos-band-{band_idx}"))
        .w_full().pb(BAND_BOTTOM_GAP_DIP).gap(BAND_HEADER_GAP_DIP)
        .child(header).child(rows_col)
}

fn build_photo_tile<S, F>(
    item: &PhotoWallItem,
    tile: &PhotoMasonryTile,
    ctx: &PhotosRenderCtx<'_>,
    on_event: F,
) -> El
where
    S: 'static,
    F: Fn(&mut S, PhotosWallEvent) + Clone + 'static,
{
    let palette = ctx.theme.palette();
    let (select_id, open_path, ql_path) = (item.id.clone(), item.path.clone(), item.path.clone());
    let (sel_cb, open_cb, ql_cb) = (on_event.clone(), on_event.clone(), on_event);

    let media_surface = if let Some(px) = &item.thumbnail {
        el().w_full().h_full().pixels_fit(px, SurfaceFit::Fill).a11y_hidden()
    } else {
        col().w_full().h_full().fill(ctx.colors.skeleton_bg).center()
            .child(icon(&MacIcon::PHOTO, 24.0).color(palette.label_quaternary).a11y_hidden())
    };

    let ql_btn = el()
        .key(format!("nanofiles-photo-ql-{}", tile.item_index))
        .role("button").label(ctx.s.ctx_quick_look).help(ctx.s.ctx_quick_look)
        .size(22.0, 22.0).radius(11.0).center()
        .fill(ctx.colors.timeline_scrubber_bg).hover(ctx.colors.row_hover_bg)
        .hit().no_window_drag()
        .on_press(move |st: &mut S| ql_cb(st, PhotosWallEvent::QuickLook(ql_path.clone())))
        .child(icon(&MacIcon::EYE, 11.0).color(ctx.colors.timeline_scrubber_fg).a11y_hidden())
        .pin(None, Some(6.0), Some(6.0), None);

    let mut tile_box = el()
        .key(format!("nanofiles-photo-tile-{}", tile.item_index))
        .role("button").label(item.name.clone())
        .size(tile.width_dip, tile.height_dip)
        .radius(TILE_RADIUS_DIP).continuous_corners().clip_rounded(TILE_RADIUS_DIP)
        .fill(ctx.colors.skeleton_bg)
        .border(
            if item.selected { 2.0 } else { ctx.theme.hairline_dip() },
            if item.selected { ctx.colors.grid_selected_border } else { ctx.colors.hairline },
        )
        .hover(ctx.colors.row_hover_bg).hit().no_window_drag()
        .on_press(move |st: &mut S| sel_cb(st, PhotosWallEvent::Select(select_id.clone())))
        .on_double_press(move |st: &mut S, _tx: &mut Tx| open_cb(st, PhotosWallEvent::Open(open_path.clone())))
        .child(media_surface)
        .child(ql_btn);

    if tile.width_dip >= 120.0 {
        let caption = item.exif_summary.as_deref().unwrap_or(item.name.as_str());
        tile_box = tile_box.child(
            row()
                .max_w((tile.width_dip - 12.0).max(40.0)).h(20.0).px(7.0).radius(6.0).center_y()
                .fill(ctx.colors.timeline_scrubber_bg)
                .child(text(caption).font(TextStyle::new(10.0, 520.0)).color(ctx.colors.timeline_scrubber_fg).truncate())
                .pin(Some(6.0), None, None, Some(6.0)),
        );
    }
    tile_box
}

fn build_zoom_control_pill<S, F>(target_row_h: f32, ctx: &PhotosRenderCtx<'_>, on_event: F) -> El
where
    S: 'static,
    F: Fn(&mut S, PhotosWallEvent) + Clone + 'static,
{
    let (out_cb, in_cb) = (on_event.clone(), on_event);
    let (next_out, next_in) = (step_photo_zoom(target_row_h, -1), step_photo_zoom(target_row_h, 1));
    let pct = photo_zoom_percent(target_row_h);

    let pill = row()
        .key("nanofiles-photos-zoom-pill").role("group").label(ctx.s.grid_zoom_label)
        .h(28.0).px(6.0).gap(4.0).radius(14.0).continuous_corners().clip_rounded(14.0)
        .border(ctx.theme.hairline_dip(), ctx.colors.quick_look_border).center_y()
        .child(
            el().key("nanofiles-photos-zoom-out").role("button").label(ctx.s.ql_zoom_out).help(ctx.s.ql_zoom_out)
                .size(20.0, 20.0).radius(10.0).center().hover(ctx.colors.row_hover_bg).hit().no_window_drag()
                .on_press(move |st: &mut S| out_cb(st, PhotosWallEvent::SetZoom(next_out)))
                .child(icon(&MacIcon::MINUS, 10.0).color(ctx.colors.timeline_scrubber_fg).a11y_hidden()),
        )
        .child(text(format!("{pct}%")).font(TextStyle::new(10.5, 600.0).tabular_nums()).color(ctx.colors.timeline_scrubber_fg))
        .child(
            el().key("nanofiles-photos-zoom-in").role("button").label(ctx.s.ql_zoom_in).help(ctx.s.ql_zoom_in)
                .size(20.0, 20.0).radius(10.0).center().hover(ctx.colors.row_hover_bg).hit().no_window_drag()
                .on_press(move |st: &mut S| in_cb(st, PhotosWallEvent::SetZoom(next_in)))
                .child(icon(&MacIcon::PLUS, 10.0).color(ctx.colors.timeline_scrubber_fg).a11y_hidden()),
        );

    let styled = if ctx.theme.reduce_transparency {
        pill.fill(ctx.colors.timeline_scrubber_bg)
    } else {
        apply_liquid_glass_with_spec(pill, ctx.theme, GlassTier::Small, 14.0, None, 1.0)
    };
    apply_elevation_shadow_level(styled, ctx.theme, ShadowElevation::Popover)
}

fn sample_timeline_marks(marks: &[PhotoTimelineMark]) -> Vec<&PhotoTimelineMark> {
    if marks.len() <= MAX_SCRUBBER_MARKS {
        return marks.iter().collect();
    }
    let last = marks.len() - 1;
    (0..MAX_SCRUBBER_MARKS).map(|slot| &marks[(slot * last) / (MAX_SCRUBBER_MARKS - 1)]).collect()
}

fn build_timeline_scrubber<S, F>(
    marks: &[PhotoTimelineMark],
    scroll_y: f32,
    ctx: &PhotosRenderCtx<'_>,
    on_event: F,
) -> El
where
    S: 'static,
    F: Fn(&mut S, PhotosWallEvent) + Clone + 'static,
{
    let sampled = sample_timeline_marks(marks);
    let active_idx = sampled.iter().rposition(|m| m.y_offset_dip <= scroll_y + 40.0).unwrap_or(0);

    let mut rail = col()
        .key("nanofiles-photos-timeline").role("navigation").label(ctx.s.photos_timeline_label)
        .w(62.0).py(6.0).px(4.0).gap(2.0).radius(12.0).continuous_corners().clip_rounded(12.0)
        .border(ctx.theme.hairline_dip(), ctx.colors.quick_look_border).items_center();

    for (idx, mark) in sampled.iter().enumerate() {
        let is_active = idx == active_idx;
        let target_y = mark.y_offset_dip;
        let cb = on_event.clone();
        rail = rail.child(
            row()
                .key(format!("nanofiles-photos-mark-{idx}")).role("button").label(mark.label.clone())
                .w_full().h(20.0).px(4.0).radius(6.0).center()
                .fill(if is_active { ctx.colors.status_pill_bg } else { Color::TRANSPARENT })
                .hover(ctx.colors.row_hover_bg).hit().no_window_drag()
                .on_press(move |st: &mut S, tx: &mut Tx| {
                    tx.scroll_to_instant("nanofiles-photos-scroll", 0.0, target_y.max(0.0));
                    cb(st, PhotosWallEvent::JumpToOffset(target_y));
                })
                .child(
                    text(&mark.label)
                        .font(TextStyle::new(9.5, if is_active { 660.0 } else { 500.0 }).tabular_nums())
                        .color(if is_active { ctx.theme.accent_color() } else { ctx.colors.timeline_scrubber_fg })
                        .truncate(),
                ),
        );
    }

    let styled = if ctx.theme.reduce_transparency {
        rail.fill(ctx.colors.timeline_scrubber_bg)
    } else {
        apply_liquid_glass_with_spec(rail, ctx.theme, GlassTier::Small, 12.0, None, 1.0)
    };
    apply_elevation_shadow_level(styled, ctx.theme, ShadowElevation::Popover)
}

/// Adapts the active tab's image/media entries and hydrated EXIF metadata into the Photos Wall
/// Masonry gallery with `Ctrl+Scroll` continuous zoom support (`QL-P2-02`).
#[allow(clippy::too_many_arguments)]
pub(super) fn build_photos_pane_view(
    state: &NanoFilesState,
    pane_idx: usize,
    tab: &FilesTabState,
    pane_w: f32,
    viewport_h: f32,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let selected_set: HashSet<&str> = tab.selected_ids.iter().map(String::as_str).collect();
    let items: Vec<PhotoWallItem> = tab
        .entries
        .iter()
        .filter(|entry| {
            !entry.is_dir
                && matches!(
                    entry.icon_kind,
                    FilesEntryIconKind::Image | FilesEntryIconKind::Vector | FilesEntryIconKind::Video
                )
        })
        .map(|entry| {
            let key = entry.path.to_ascii_lowercase();
            let meta = state.photo_meta.get(&key);
            let selected = selected_set.contains(entry.id.as_str());
            PhotoWallItem {
                id: entry.id.clone(),
                path: entry.path.clone(),
                name: entry.display_name.clone(),
                width: meta.map_or(0, |m| m.width),
                height: meta.map_or(0, |m| m.height),
                taken_unix_secs: meta.and_then(|m| m.taken_unix_secs),
                modified_unix_secs: meta.map_or(0, |m| m.modified_unix_secs),
                exif_summary: meta.and_then(|m| m.exif_summary.clone()),
                selected,
                thumbnail: entry.thumbnail.clone(),
            }
        })
        .collect();

    let on_action = state.on_action.clone();
    let on_scroll: Option<Arc<dyn Fn(f32) + Send + Sync>> = on_action.map(|cb| {
        Arc::new(move |offset_y: f32| {
            cb(FilesAction::View(FilesViewAction::UpdateScrollOffset(
                pane_idx,
                offset_y.max(0.0),
            )));
        }) as Arc<dyn Fn(f32) + Send + Sync>
    });

    build_photos_wall_inner(
        &items,
        tab.scroll_offset,
        pane_w,
        viewport_h,
        state.photos_row_height,
        theme,
        colors,
        state.locale,
        on_scroll,
        move |st: &mut NanoFilesState, ev: PhotosWallEvent| match ev {
            PhotosWallEvent::Select(id) => {
                if let Some(idx) = st
                    .pane(pane_idx)
                    .current_tab()
                    .and_then(|t| t.entries.iter().position(|e| e.id == id))
                {
                    st.dispatch(FilesAction::Selection(FilesSelectionAction::SelectEntry {
                        pane: pane_idx,
                        index: idx,
                        ctrl: false,
                        shift: false,
                    }));
                }
            }
            PhotosWallEvent::Open(path) => {
                st.dispatch(FilesAction::Nav(FilesNavAction::OpenEntry(pane_idx, path)));
            }
            PhotosWallEvent::QuickLook(path) => {
                st.dispatch(FilesAction::View(FilesViewAction::QuickLookPath(pane_idx, path)));
            }
            PhotosWallEvent::JumpToOffset(y) => {
                if let Some(t) = st.pane_mut(pane_idx).current_tab_mut() {
                    t.scroll_offset = y.max(0.0);
                }
                st.dispatch(FilesAction::View(FilesViewAction::UpdateScrollOffset(
                    pane_idx,
                    y.max(0.0),
                )));
            }
            PhotosWallEvent::SetZoom(next_h) => {
                let clamped = st.set_photos_row_height(next_h);
                st.dispatch(FilesAction::View(FilesViewAction::StepPhotosZoom(clamped)));
            }
        },
    )
    .on_wheel(|st: &mut NanoFilesState, ev: WheelEvent, _tx| {
        if (ev.mods.ctrl || ev.mods.cmd) && ev.dy.abs() > 0.1 {
            let delta = if ev.dy < 0.0 { 1 } else { -1 };
            let next = st.set_photos_row_height(step_photo_zoom(st.photos_row_height, delta));
            st.dispatch(FilesAction::View(FilesViewAction::StepPhotosZoom(next)));
            true
        } else {
            false
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_ui::colors::files_colors;

    fn make_item(id: &str, w: u32, h: u32, taken: Option<i64>, modified: i64) -> PhotoWallItem {
        PhotoWallItem {
            id: id.to_owned(),
            path: format!("C:\\Photos\\{id}.jpg"),
            name: format!("{id}.jpg"),
            width: w,
            height: h,
            taken_unix_secs: taken,
            modified_unix_secs: modified,
            exif_summary: Some("24mm · f/1.8 · ISO 200".to_owned()),
            selected: false,
            thumbnail: None,
        }
    }

    #[test]
    fn masonry_preserves_aspect_ratios_and_groups_chronologically() {
        let items = vec![
            make_item("pano", 4000, 1000, Some(1_736_000_000), 1_736_000_000),
            make_item("tall", 1000, 4000, Some(1_736_100_000), 1_736_100_000),
            make_item("square", 2000, 2000, Some(1_704_200_000), 1_704_200_000),
            make_item("unknown", 1920, 1080, None, 0),
        ];
        let (bands, marks, total_h) = compute_masonry_bands(&items, 960.0, 160.0, 8.0, "Unknown Date");
        assert_eq!((bands.len(), marks.len()), (3, 3));
        assert!(total_h > 300.0);
        assert_eq!((bands[0].label.as_str(), bands[1].label.as_str(), bands[2].label.as_str()), ("2025-01", "2024-01", "Unknown Date"));
        assert!(marks[0].y_offset_dip < marks[1].y_offset_dip && marks[1].y_offset_dip < marks[2].y_offset_dip);
        for band in &bands {
            for r in &band.rows {
                for tile in &r.tiles {
                    let ratio = tile.width_dip / tile.height_dip;
                    assert!((0.44..=2.61).contains(&ratio), "ratio out of clamp: {ratio}");
                }
            }
        }
    }

    #[test]
    fn virtual_band_culling_limits_visible_slice_and_computes_exact_spacers() {
        let spans: Vec<(f32, f32)> = (0..200).map(|i| (i as f32 * 250.0, 250.0)).collect();
        let (start, end, top, bottom) = compute_visible_band_range(&spans, 10_000.0, 800.0);
        assert!(start > 30 && end < 55, "unexpected slice {start}..{end}");
        let rendered_h: f32 = spans[start..end].iter().map(|&(_, h)| h).sum();
        let total_h: f32 = spans.iter().map(|&(_, h)| h).sum();
        assert!((top + rendered_h + bottom - total_h).abs() < 0.01);
    }

    #[test]
    fn zoom_helpers_clamp_and_view_builds_across_themes() {
        assert_eq!(clamp_photo_row_height(10.0), PHOTOS_MIN_ROW_HEIGHT_DIP);
        assert_eq!(clamp_photo_row_height(999.0), PHOTOS_MAX_ROW_HEIGHT_DIP);
        assert!(step_photo_zoom(PHOTOS_DEFAULT_ROW_HEIGHT_DIP, 1) > PHOTOS_DEFAULT_ROW_HEIGHT_DIP);
        let mut items = vec![
            make_item("a", 1600, 1200, Some(1_736_200_000), 1_736_200_000),
            make_item("b", 1200, 1600, Some(1_736_150_000), 1_736_150_000),
        ];
        items[0].selected = true;
        items[0].thumbnail = Some(Pixels::from_rgba(4, 4, vec![200; 64]));
        for (dark, rt) in [(false, false), (true, false), (false, true), (true, true)] {
            let th = MacTheme { dark, reduce_transparency: rt, ..Default::default() };
            let cols = files_colors(dark, rt);
            let _ = build_photos_wall_view(&[], 0.0, 960.0, 640.0, 168.0, &th, &cols, UiLocale::EnUs, |_: &mut (), _| {});
            let _ = build_photos_wall_view(&items, 0.0, 960.0, 640.0, 168.0, &th, &cols, UiLocale::ZhCn, |_: &mut (), _| {});
        }
    }
}
