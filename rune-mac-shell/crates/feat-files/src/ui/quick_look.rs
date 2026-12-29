//! Interactive Space-key Quick Look overlay mounting multi-format rich stages, EXIF info strip,
//! image zoom/rotate viewport, keyboard navigation, and Liquid Glass bottom action bar (`QL`).

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock};

use macos_kit::MacTheme;
use macos_kit::icons::MacIcon;
use macos_kit::materials::{
    ShadowElevation, apply_elevation_shadow_level, apply_liquid_glass_with_spec,
};
use macos_kit::tokens::GlassTier;
use rune::{
    Color, Drag, El, Key, KeyEvent, Phase, Pixels, ScrollSpec, SurfaceFit, TextStyle, Tx,
    WheelEvent, col, el, icon, row, spacer, text,
};

use shell_ui::colors::FilesColors;
use shell_ui::i18n::files::{FilesStrings, files_strings};

use super::model::{FilesAction, FilesQuickLookState, FilesViewAction, QuickLookPreviewKind};
use super::quick_look_rich::{
    QlActionBarConfig, QlImageTransform, QlOfficeDoc, QlRichAction, QlStageCtx,
    build_exif_info_strip, build_hex_stage, build_highlighted_code_stage, build_markdown_stage,
    build_office_stage, build_pdf_stage, build_quick_look_action_bar, build_video_audio_stage,
};
use super::state::NanoFilesState;

const QL_PILL_HEIGHT_DIP: f32 = 44.0;
const QL_STAGE_PILL_GAP_DIP: f32 = 12.0;
const QL_MEDIA_RADIUS_DIP: f32 = 12.0;

/// Builds the interactive Quick Look overlay when `state.quick_look.visible`.
///
/// Clicking anywhere outside the preview stage, EXIF strip, or bottom glass action bar dismisses
/// the overlay.
pub fn build_quick_look_overlay(
    state: &NanoFilesState,
    win_w: f32,
    win_h: f32,
    theme: &MacTheme,
    colors: &FilesColors,
) -> Option<El> {
    if !state.quick_look.visible {
        return None;
    }
    let s = files_strings(state.locale);
    let ql = &state.quick_look;
    let ctx = QlStageCtx {
        win_w,
        win_h,
        theme,
        colors,
        locale: state.locale,
    };

    let stage_inner = build_preview_stage(ql, &ctx, s);
    let stage = el()
        .key("nanofiles-ql-stage")
        .hit()
        .on_press(|_: &mut NanoFilesState| {})
        .child(stage_inner);

    let bar_cfg = build_action_bar_config(ql);
    let action_bar = el()
        .key("nanofiles-ql-pill")
        .hit()
        .on_press(|_: &mut NanoFilesState| {})
        .child(build_quick_look_action_bar(
            &bar_cfg,
            &ctx,
            handle_quick_look_rich_action,
        ));

    let mut scrim = col()
        .key("nanofiles-quick-look-scrim")
        .w_full()
        .h_full()
        .fill(colors.modal_scrim)
        .center()
        .gap(QL_STAGE_PILL_GAP_DIP)
        .on_background_press(|st: &mut NanoFilesState, tx: &mut Tx| {
            st.quick_look.visible = false;
            st.dispatch(FilesAction::View(FilesViewAction::CloseQuickLook));
            tx.focus("nanofiles-root", false);
        })
        .child(stage);

    if let Some(exif) = ql.exif.as_ref()
        && let Some(strip) = build_exif_info_strip(exif, &ctx)
    {
        scrim = scrim.child(strip.hit().on_press(|_: &mut NanoFilesState| {}));
    }

    Some(scrim.child(action_bar))
}

/// Applies immediate UI state updates for a [`QlRichAction`] and forwards it to the host.
pub(super) fn handle_quick_look_rich_action(state: &mut NanoFilesState, action: QlRichAction) {
    match action {
        QlRichAction::ZoomIn => state.quick_look.transform.zoom_in(),
        QlRichAction::ZoomOut => state.quick_look.transform.zoom_out(),
        QlRichAction::ZoomFit => state.quick_look.transform.set_fit(),
        QlRichAction::ZoomActual => state.quick_look.transform.set_actual_size(),
        QlRichAction::RotateLeft => state.quick_look.transform.rotate_left(),
        QlRichAction::RotateRight => state.quick_look.transform.rotate_right(),
        QlRichAction::ToggleHexMode => {
            state.quick_look.hex_mode = !state.quick_look.hex_mode;
        }
        QlRichAction::OfficeSelectSheet(idx) => {
            if let QuickLookPreviewKind::Office(QlOfficeDoc::Xlsx {
                sheets,
                active_sheet,
            }) = &mut state.quick_look.preview_kind
                && !sheets.is_empty()
            {
                *active_sheet = idx.min(sheets.len() - 1);
            }
        }
        QlRichAction::MediaToggleMute => {
            if let QuickLookPreviewKind::VideoAudio(player) = &mut state.quick_look.preview_kind {
                player.muted = !player.muted;
            }
        }
        QlRichAction::MediaToggleFullscreen => {
            if let QuickLookPreviewKind::VideoAudio(player) = &mut state.quick_look.preview_kind {
                player.fullscreen = !player.fullscreen;
            }
        }
        QlRichAction::Close => {
            state.quick_look.visible = false;
            state.dispatch(FilesAction::View(FilesViewAction::CloseQuickLook));
            return;
        }
        QlRichAction::PrevItem
        | QlRichAction::NextItem
        | QlRichAction::OpenDefault
        | QlRichAction::CopyPath
        | QlRichAction::CopyContent
        | QlRichAction::LoadMoreTextLines
        | QlRichAction::PdfPrevPage
        | QlRichAction::PdfNextPage
        | QlRichAction::MediaTogglePlay
        | QlRichAction::MediaSeekDelta(_) => {}
    }
    state.dispatch(FilesAction::View(FilesViewAction::QuickLookAction(action)));
}

/// Handles keyboard shortcuts while the Quick Look overlay is open (`QL-P0-03`, `QL-P2-01`).
pub(super) fn handle_quick_look_key(
    state: &mut NanoFilesState,
    ev: &KeyEvent,
    tx: &mut Tx,
) -> bool {
    if !state.quick_look.visible || ev.mods.alt {
        return false;
    }
    let is_image = matches!(
        state.quick_look.preview_kind,
        QuickLookPreviewKind::Image(..) | QuickLookPreviewKind::Svg { .. }
    );
    let is_video = matches!(
        state.quick_look.preview_kind,
        QuickLookPreviewKind::VideoAudio(_)
    );
    match &ev.key {
        Key::Left if is_video => {
            handle_quick_look_rich_action(state, QlRichAction::MediaSeekDelta(-5_000));
            true
        }
        Key::Right if is_video => {
            handle_quick_look_rich_action(state, QlRichAction::MediaSeekDelta(5_000));
            true
        }
        Key::Up | Key::PageUp => {
            handle_quick_look_rich_action(state, QlRichAction::PrevItem);
            true
        }
        Key::Down | Key::PageDown => {
            handle_quick_look_rich_action(state, QlRichAction::NextItem);
            true
        }
        Key::Left => {
            handle_quick_look_rich_action(state, QlRichAction::PrevItem);
            true
        }
        Key::Right => {
            handle_quick_look_rich_action(state, QlRichAction::NextItem);
            true
        }
        Key::Text(ch) if ch == " " => {
            handle_quick_look_rich_action(state, QlRichAction::Close);
            tx.focus("nanofiles-root", false);
            true
        }
        Key::Text(ch) if is_video && (ch == "k" || ch == "K") => {
            handle_quick_look_rich_action(state, QlRichAction::MediaTogglePlay);
            true
        }
        Key::Text(ch) if is_image && (ch == "+" || ch == "=") => {
            handle_quick_look_rich_action(state, QlRichAction::ZoomIn);
            true
        }
        Key::Text(ch) if is_image && (ch == "-" || ch == "_") => {
            handle_quick_look_rich_action(state, QlRichAction::ZoomOut);
            true
        }
        Key::Text(ch) if is_image && ch == "0" => {
            handle_quick_look_rich_action(state, QlRichAction::ZoomFit);
            true
        }
        Key::Text(ch) if is_image && ch == "1" => {
            handle_quick_look_rich_action(state, QlRichAction::ZoomActual);
            true
        }
        _ => false,
    }
}

/// Formats the concise metadata string displayed in the bottom Quick Look action bar.
pub(super) fn format_quick_look_meta(ql: &FilesQuickLookState) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(4);
    if !ql.kind_label.trim().is_empty() {
        parts.push(ql.kind_label.trim().to_owned());
    }
    match &ql.preview_kind {
        QuickLookPreviewKind::Image(_, w, h) if *w > 0 && *h > 0 => {
            parts.push(format!("{w} × {h}"));
        }
        QuickLookPreviewKind::Svg { width, height, .. } if *width > 0 && *height > 0 => {
            parts.push(format!("{width} × {height}"));
        }
        _ => {}
    }
    if !ql.size_label.trim().is_empty() {
        parts.push(ql.size_label.trim().to_owned());
    }
    if !ql.modified_label.trim().is_empty() {
        parts.push(ql.modified_label.trim().to_owned());
    }
    parts.join(" · ")
}

fn build_action_bar_config(ql: &FilesQuickLookState) -> QlActionBarConfig {
    let show_image_controls = matches!(
        ql.preview_kind,
        QuickLookPreviewKind::Image(..) | QuickLookPreviewKind::Svg { .. }
    );
    let show_copy_content = matches!(
        ql.preview_kind,
        QuickLookPreviewKind::Text { .. }
            | QuickLookPreviewKind::HighlightedCode { .. }
            | QuickLookPreviewKind::Markdown { .. }
            | QuickLookPreviewKind::Office(_)
            | QuickLookPreviewKind::Svg { .. }
            | QuickLookPreviewKind::Hex(_)
    );
    let show_hex_toggle = !matches!(ql.preview_kind, QuickLookPreviewKind::Directory { .. });
    let show_svg_badge = matches!(ql.preview_kind, QuickLookPreviewKind::Svg { .. });

    QlActionBarConfig {
        title: ql.title.clone(),
        meta: format_quick_look_meta(ql),
        show_image_controls,
        show_hex_toggle,
        hex_mode_active: ql.hex_mode || matches!(ql.preview_kind, QuickLookPreviewKind::Hex(_)),
        show_copy_content,
        show_svg_badge,
        zoom_percent: ql.transform.zoom_percent(),
        can_prev: ql.can_prev,
        can_next: ql.can_next,
    }
}

fn build_preview_stage(ql: &FilesQuickLookState, ctx: &QlStageCtx<'_>, s: &FilesStrings) -> El {
    match &ql.preview_kind {
        QuickLookPreviewKind::Image(pixels, width, height) => {
            build_image_stage(pixels.as_ref(), *width, *height, ql.transform, ctx)
        }
        QuickLookPreviewKind::Text {
            content,
            language,
            truncated,
        } => build_text_stage(content, language, *truncated, ctx, s),
        QuickLookPreviewKind::HighlightedCode {
            lines,
            language,
            encoding,
            has_more,
            ..
        } => build_highlighted_code_stage(
            lines,
            language,
            encoding,
            *has_more,
            ctx,
            handle_quick_look_rich_action,
        ),
        QuickLookPreviewKind::Markdown { blocks, .. } => build_markdown_stage(blocks, ctx),
        QuickLookPreviewKind::Pdf(pdf) => build_pdf_stage(pdf, ctx, handle_quick_look_rich_action),
        QuickLookPreviewKind::Office(doc) => {
            build_office_stage(doc, ctx, handle_quick_look_rich_action)
        }
        QuickLookPreviewKind::Svg {
            svg_markup,
            width,
            height,
        } => build_svg_stage(svg_markup, *width, *height, ql.transform, ctx, s),
        QuickLookPreviewKind::Hex(hex) => build_hex_stage(hex, ctx),
        QuickLookPreviewKind::VideoAudio(player) => {
            build_video_audio_stage(player, ctx, handle_quick_look_rich_action)
        }
        QuickLookPreviewKind::Archive { items, total } => build_archive_stage(items, *total, ctx, s),
        QuickLookPreviewKind::Directory {
            item_count,
            total_size,
        } => build_directory_stage(*item_count, total_size, s, ctx.theme, ctx.colors),
        QuickLookPreviewKind::Meta { detail } => build_meta_stage(detail, ctx.theme, ctx.colors),
    }
}

struct ZoomViewportLayout {
    vp_w: f32,
    vp_h: f32,
    img_w: f32,
    img_h: f32,
    max_pan_x: f32,
    max_pan_y: f32,
}

fn compute_zoom_viewport_layout(
    base_w: f32,
    base_h: f32,
    max_w: f32,
    max_h: f32,
    transform: QlImageTransform,
) -> ZoomViewportLayout {
    let (img_w, img_h) = if transform.fit_mode {
        (base_w, base_h)
    } else {
        let zoom = QlImageTransform::clamp_zoom(transform.zoom);
        ((base_w * zoom).max(32.0), (base_h * zoom).max(32.0))
    };
    let vp_w = img_w.min(max_w);
    let vp_h = img_h.min(max_h);
    let max_pan_x = ((img_w - vp_w) * 0.5).max(0.0);
    let max_pan_y = ((img_h - vp_h) * 0.5).max(0.0);
    ZoomViewportLayout { vp_w, vp_h, img_w, img_h, max_pan_x, max_pan_y }
}

fn build_zoomable_pixel_viewport(
    key: &'static str,
    px: &Pixels,
    layout: ZoomViewportLayout,
    transform: QlImageTransform,
    radius: f32,
) -> El {
    let pan_x = transform.pan_x.clamp(-layout.max_pan_x, layout.max_pan_x);
    let pan_y = transform.pan_y.clamp(-layout.max_pan_y, layout.max_pan_y);
    let img_x = (layout.vp_w - layout.img_w) * 0.5 + pan_x;
    let img_y = (layout.vp_h - layout.img_h) * 0.5 + pan_y;
    let drag_origin = Arc::new(Mutex::new((pan_x, pan_y)));
    let (max_pan_x, max_pan_y) = (layout.max_pan_x, layout.max_pan_y);

    let inner = el()
        .key(format!("{key}-inner"))
        .absolute(img_x, img_y)
        .size(layout.img_w, layout.img_h)
        .pixels_fit(px, SurfaceFit::Fit)
        .a11y_hidden();

    el()
        .key(key)
        .size(layout.vp_w, layout.vp_h)
        .radius(radius)
        .continuous_corners()
        .clip_rounded(radius)
        .hit()
        .no_window_drag()
        .on_wheel(|st: &mut NanoFilesState, ev: WheelEvent, _tx| {
            if ev.dy.abs() > 0.1 {
                let act = if ev.dy < 0.0 {
                    QlRichAction::ZoomIn
                } else {
                    QlRichAction::ZoomOut
                };
                handle_quick_look_rich_action(st, act);
                true
            } else {
                false
            }
        })
        .on_drag(move |st: &mut NanoFilesState, d: &mut Drag, tx: &mut Tx| {
            if max_pan_x <= 0.5 && max_pan_y <= 0.5 {
                tx.live_only();
                return;
            }
            match d.phase {
                Phase::Down => {
                    let mut origin = drag_origin.lock().unwrap_or_else(|e| e.into_inner());
                    *origin = (
                        st.quick_look.transform.pan_x.clamp(-max_pan_x, max_pan_x),
                        st.quick_look.transform.pan_y.clamp(-max_pan_y, max_pan_y),
                    );
                    tx.live_only();
                }
                Phase::Move | Phase::Up => {
                    let origin = *drag_origin.lock().unwrap_or_else(|e| e.into_inner());
                    if d.cancelled() {
                        st.quick_look.transform.pan_x = origin.0;
                        st.quick_look.transform.pan_y = origin.1;
                    } else {
                        tx.instant();
                        st.quick_look.transform.pan_x =
                            (origin.0 + d.dx).clamp(-max_pan_x, max_pan_x);
                        st.quick_look.transform.pan_y =
                            (origin.1 + d.dy).clamp(-max_pan_y, max_pan_y);
                    }
                }
            }
        })
        .child(inner)
}

fn build_image_stage(
    pixels: Option<&rune::Pixels>,
    width: u32,
    height: u32,
    transform: QlImageTransform,
    ctx: &QlStageCtx<'_>,
) -> El {
    let max_w = (ctx.win_w * 0.78).clamp(280.0, 960.0);
    let max_h = ((ctx.win_h - QL_PILL_HEIGHT_DIP - QL_STAGE_PILL_GAP_DIP - 72.0) * 0.84)
        .clamp(180.0, 620.0);
    let (rot_w, rot_h) = if transform.rotation_deg % 180 != 0 {
        (height, width)
    } else {
        (width, height)
    };
    let (base_w, base_h) = fit_dimensions(rot_w, rot_h, max_w, max_h);
    let layout = compute_zoom_viewport_layout(base_w, base_h, max_w, max_h, transform);

    if let Some(px) = pixels {
        let img = build_zoomable_pixel_viewport(
            "nanofiles-ql-image-canvas",
            px,
            layout,
            transform,
            QL_MEDIA_RADIUS_DIP,
        );
        return apply_elevation_shadow_level(img, ctx.theme, ShadowElevation::WindowActive);
    }

    let placeholder = col()
        .key("nanofiles-ql-image-placeholder")
        .size(base_w.min(440.0), base_h.min(300.0))
        .radius(QL_MEDIA_RADIUS_DIP)
        .continuous_corners()
        .clip_rounded(QL_MEDIA_RADIUS_DIP)
        .border(1.0, ctx.colors.quick_look_border)
        .center()
        .child(
            icon(&MacIcon::PHOTO, 52.0)
                .color(ctx.colors.icon_image)
                .a11y_hidden(),
        );
    apply_floating_glass_block(placeholder, QL_MEDIA_RADIUS_DIP, ctx.theme, ctx.colors)
}

type SvgRasterCacheEntry = (u64, u32, Pixels, u32, u32);

fn rasterize_svg_cached(svg_markup: &str, target_px: u32) -> Option<(Pixels, u32, u32)> {
    static CACHE: OnceLock<Mutex<Option<SvgRasterCacheEntry>>> = OnceLock::new();
    let clamped_px = target_px.clamp(128, 2048);
    let mut hasher = DefaultHasher::new();
    svg_markup.hash(&mut hasher);
    let key_hash = hasher.finish();

    let cache = CACHE.get_or_init(|| Mutex::new(None));
    {
        let guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((h, px_sz, pixels, rw, rh)) = guard.as_ref()
            && *h == key_hash
            && *px_sz == clamped_px
        {
            return Some((pixels.clone(), *rw, *rh));
        }
    }

    let (rw, rh, rgba) = rune::image::svg_rgba(svg_markup.as_bytes(), clamped_px).ok()?;
    if rw == 0 || rh == 0 {
        return None;
    }
    let pixels = Pixels::from_rgba(rw, rh, rgba);
    {
        let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some((key_hash, clamped_px, pixels.clone(), rw, rh));
    }
    Some((pixels, rw, rh))
}

fn build_svg_stage(
    svg_markup: &str,
    width: u32,
    height: u32,
    transform: QlImageTransform,
    ctx: &QlStageCtx<'_>,
    s: &FilesStrings,
) -> El {
    let palette = ctx.theme.palette();
    let box_w = (ctx.win_w * 0.68).clamp(400.0, 740.0).min((ctx.win_w - 40.0).max(260.0));
    let box_h = ((ctx.win_h - 130.0) * 0.72).clamp(220.0, 480.0);
    let dim_text = if width > 0 && height > 0 {
        format!("{width} × {height} · {}%", transform.zoom_percent())
    } else {
        format!("{}%", transform.zoom_percent())
    };
    let canvas_max_w = (box_w - 32.0).max(160.0);
    let canvas_max_h = (box_h - 64.0).max(120.0);
    let zoom = if transform.fit_mode {
        1.0
    } else {
        QlImageTransform::clamp_zoom(transform.zoom)
    };
    let raster_px = ((canvas_max_w.max(canvas_max_h) * zoom.min(4.0) * ctx.theme.dpi_scale.max(1.0))
        .round() as u32)
        .clamp(128, 2048);

    let stage_content = if let Some((px, rw, rh)) = rasterize_svg_cached(svg_markup, raster_px) {
        let eff_w = if width > 0 { width } else { rw };
        let eff_h = if height > 0 { height } else { rh };
        let (base_w, base_h) = fit_dimensions(eff_w, eff_h, canvas_max_w, canvas_max_h);
        let layout =
            compute_zoom_viewport_layout(base_w, base_h, canvas_max_w, canvas_max_h, transform);
        el()
            .key("nanofiles-ql-svg-canvas-wrap")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .radius(10.0)
            .fill(ctx.colors.quick_look_code_bg)
            .center()
            .child(build_zoomable_pixel_viewport(
                "nanofiles-ql-svg-vector",
                &px,
                layout,
                transform,
                8.0,
            ))
    } else {
        let preview_lines: String = svg_markup.lines().take(24).collect::<Vec<_>>().join("\n");
        col()
            .key("nanofiles-ql-svg-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .padding(12.0)
            .radius(10.0)
            .fill(ctx.colors.quick_look_code_bg)
            .scroll(ScrollSpec::default())
            .child(
                text(preview_lines)
                    .font(TextStyle::new(11.5, 420.0))
                    .color(palette.label_primary),
            )
    };

    let body = col()
        .key("nanofiles-ql-svg-stage")
        .size(box_w, box_h)
        .padding(16.0)
        .gap(10.0)
        .radius(14.0)
        .continuous_corners()
        .clip_rounded(14.0)
        .border(1.0, ctx.colors.quick_look_border)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    row()
                        .h(20.0)
                        .px(8.0)
                        .radius(10.0)
                        .center()
                        .fill(ctx.colors.status_pill_bg)
                        .child(
                            text(s.ql_svg_badge)
                                .font(TextStyle::new(10.0, 640.0))
                                .color(ctx.theme.accent_color()),
                        ),
                )
                .child(spacer())
                .child(
                    text(dim_text)
                        .font(TextStyle::new(11.0, 520.0))
                        .color(palette.label_secondary),
                ),
        )
        .child(stage_content);
    apply_floating_glass_block(body, 14.0, ctx.theme, ctx.colors)
}

fn fit_dimensions(w: u32, h: u32, max_w: f32, max_h: f32) -> (f32, f32) {
    if w == 0 || h == 0 {
        return (max_w.min(540.0), max_h.min(360.0));
    }
    let wf = w as f32;
    let hf = h as f32;
    let scale = (max_w / wf).min(max_h / hf).min(1.0);
    ((wf * scale).max(120.0), (hf * scale).max(100.0))
}

fn build_text_stage(
    content: &str,
    language: &str,
    truncated: bool,
    ctx: &QlStageCtx<'_>,
    s: &FilesStrings,
) -> El {
    let palette = ctx.theme.palette();
    let box_w = (ctx.win_w * 0.68).clamp(400.0, 720.0).min((ctx.win_w - 40.0).max(260.0));
    let box_h = ((ctx.win_h - 120.0) * 0.72).clamp(220.0, 480.0);

    let mut wrap = col()
        .key("nanofiles-ql-text-stage")
        .size(box_w, box_h)
        .padding(16.0)
        .gap(8.0)
        .radius(14.0)
        .continuous_corners()
        .clip_rounded(14.0)
        .border(1.0, ctx.colors.quick_look_border);

    if !language.is_empty() || truncated {
        let mut bar = row().w_full().gap(8.0).center_y();
        if !language.is_empty() {
            bar = bar.child(
                row()
                    .h(18.0)
                    .px(7.0)
                    .radius(9.0)
                    .fill(ctx.colors.status_pill_bg)
                    .center()
                    .child(
                        text(language.to_uppercase())
                            .font(TextStyle::new(10.0, 620.0))
                            .color(ctx.theme.accent_color()),
                    ),
            );
        }
        if truncated {
            bar = bar.child(
                text(s.ql_truncated_notice)
                    .font(TextStyle::new(11.0, 450.0))
                    .color(palette.label_tertiary),
            );
        }
        wrap = wrap.child(bar);
    }

    let body = wrap.child(
        col()
            .key("nanofiles-ql-text-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .padding(12.0)
            .radius(10.0)
            .fill(ctx.colors.quick_look_code_bg)
            .scroll(ScrollSpec::default())
            .child(
                text(content)
                    .font(TextStyle::new(12.0, 420.0))
                    .color(palette.label_primary),
            ),
    );
    apply_floating_glass_block(body, 14.0, ctx.theme, ctx.colors)
}

fn build_archive_stage(
    items: &[(String, String)],
    total: usize,
    ctx: &QlStageCtx<'_>,
    s: &FilesStrings,
) -> El {
    let palette = ctx.theme.palette();
    let box_w = (ctx.win_w * 0.62).clamp(380.0, 640.0).min((ctx.win_w - 40.0).max(260.0));
    let box_h = ((ctx.win_h - 120.0) * 0.66).clamp(220.0, 440.0);

    let mut list = col().w_full().gap(4.0);
    for (idx, (name, sz)) in items.iter().enumerate() {
        list = list.child(
            row()
                .key(format!("nanofiles-ql-arc-{idx}"))
                .w_full()
                .h(26.0)
                .px(8.0)
                .radius(6.0)
                .center_y()
                .fill(if idx % 2 == 1 {
                    ctx.colors.row_zebra_bg
                } else {
                    Color::TRANSPARENT
                })
                .child(
                    text(name)
                        .font(TextStyle::new(12.0, 450.0))
                        .color(palette.label_primary)
                        .truncate()
                        .grow(1.0)
                        .shrink(),
                )
                .child(
                    text(sz)
                        .font(TextStyle::new(11.5, 420.0))
                        .color(palette.label_secondary),
                ),
        );
    }

    let body = col()
        .key("nanofiles-ql-archive-stage")
        .size(box_w, box_h)
        .padding(16.0)
        .gap(8.0)
        .radius(14.0)
        .continuous_corners()
        .clip_rounded(14.0)
        .border(1.0, ctx.colors.quick_look_border)
        .child(
            row()
                .w_full()
                .center_y()
                .child(
                    text(s.ql_archive_contents)
                        .font(TextStyle::new(12.0, 600.0))
                        .color(palette.label_secondary),
                )
                .child(spacer())
                .child(
                    text(format!("{total} {}", s.items_unit))
                        .font(TextStyle::new(11.5, 500.0))
                        .color(palette.label_tertiary),
                ),
        )
        .child(
            col()
                .key("nanofiles-ql-archive-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(list),
        );
    apply_floating_glass_block(body, 14.0, ctx.theme, ctx.colors)
}

fn build_directory_stage(
    item_count: usize,
    total_size: &str,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let palette = theme.palette();
    let body = col()
        .key("nanofiles-ql-dir-stage")
        .size(340.0, 210.0)
        .padding(24.0)
        .gap(10.0)
        .radius(16.0)
        .continuous_corners()
        .clip_rounded(16.0)
        .border(1.0, colors.quick_look_border)
        .center()
        .child(
            icon(&MacIcon::FOLDER, 56.0)
                .color(colors.icon_folder)
                .a11y_hidden(),
        )
        .child(
            text(format!("{}: {item_count} {}", s.ql_items_count, s.items_unit))
                .font(TextStyle::new(14.0, 600.0))
                .color(palette.label_primary),
        )
        .child(
            text(format!("{}: {total_size}", s.ql_size))
                .font(TextStyle::new(12.5, 450.0))
                .color(palette.label_secondary),
        );
    apply_floating_glass_block(body, 16.0, theme, colors)
}

fn build_meta_stage(detail: &str, theme: &MacTheme, colors: &FilesColors) -> El {
    let palette = theme.palette();
    let body = col()
        .key("nanofiles-ql-meta-stage")
        .size(360.0, 210.0)
        .padding(24.0)
        .gap(10.0)
        .radius(16.0)
        .continuous_corners()
        .clip_rounded(16.0)
        .border(1.0, colors.quick_look_border)
        .center()
        .child(
            icon(&MacIcon::DOC, 48.0)
                .color(colors.icon_document)
                .a11y_hidden(),
        )
        .child(
            text(detail)
                .font(TextStyle::new(12.5, 450.0))
                .color(palette.label_secondary),
        );
    apply_floating_glass_block(body, 16.0, theme, colors)
}

fn apply_floating_glass_block(
    node: El,
    radius: f32,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let styled = if theme.reduce_transparency {
        node.fill(colors.quick_look_surface_bg)
    } else {
        apply_liquid_glass_with_spec(node, theme, GlassTier::MediumLarge, radius, None, 1.0)
    };
    apply_elevation_shadow_level(styled, theme, ShadowElevation::WindowActive)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::quick_look_rich::QlVideoPlayerState;
    use crate::ui::view::files_view;
    use crate::ui::{FilesDialogState, FilesFileOpAction, FilesNavAction, NANOFILES_DEFAULT_SIZE};
    use rune::{Env, Mods, Runtime};

    #[test]
    fn zoom_viewport_layout_allows_unclamped_zoom_and_pan_bounds() {
        let fit = compute_zoom_viewport_layout(400.0, 300.0, 800.0, 600.0, QlImageTransform::default());
        assert_eq!((fit.vp_w, fit.vp_h, fit.max_pan_x, fit.max_pan_y), (400.0, 300.0, 0.0, 0.0));

        let zoomed = compute_zoom_viewport_layout(
            400.0,
            300.0,
            800.0,
            600.0,
            QlImageTransform { zoom: 4.0, pan_x: 0.0, pan_y: 0.0, rotation_deg: 0, fit_mode: false },
        );
        assert_eq!((zoomed.vp_w, zoomed.vp_h), (800.0, 600.0));
        assert_eq!((zoomed.img_w, zoomed.img_h), (1600.0, 1200.0));
        assert_eq!((zoomed.max_pan_x, zoomed.max_pan_y), (400.0, 300.0));
    }

    #[test]
    fn svg_rasterizer_renders_valid_svg_and_falls_back_on_invalid_markup() {
        let valid = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><circle cx="32" cy="32" r="24" fill="#007AFF"/></svg>"##;
        let rendered = rasterize_svg_cached(valid, 256);
        assert!(rendered.is_some());
        assert!(rasterize_svg_cached("not valid xml <<<", 256).is_none());

        let mut st = NanoFilesState::sample_state(false, false, true);
        st.quick_look.preview_kind = QuickLookPreviewKind::Svg {
            svg_markup: valid.to_owned(),
            width: 64,
            height: 64,
        };
        let mut rt = Runtime::new(st, files_view, NANOFILES_DEFAULT_SIZE, Env::new(false, 1.0));
        rt.frame(0.0);
        assert!(rt.presented("nanofiles-ql-svg-vector").is_some());
    }

    #[test]
    fn video_left_right_seek_and_modal_shortcut_isolation_and_ctrl_k() {
        let emitted: Arc<Mutex<Vec<FilesAction>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = emitted.clone();
        let mut st = NanoFilesState::sample_state(false, false, true);
        st.on_action = Some(Arc::new(move |act| sink.lock().unwrap().push(act)));
        st.quick_look.preview_kind = QuickLookPreviewKind::VideoAudio(QlVideoPlayerState {
            is_video: true,
            playing: false,
            position_ms: 10_000,
            duration_ms: 60_000,
            volume: 1.0,
            muted: false,
            fullscreen: false,
            frame_pixels: None,
            frame_w: 1920,
            frame_h: 1080,
            title: "demo.mp4".to_owned(),
        });
        let mut rt = Runtime::new(st, files_view, NANOFILES_DEFAULT_SIZE, Env::new(false, 1.0));
        rt.frame(0.0);

        // Video Left/Right seek ±5s; Delete/Backspace/F2/Ctrl+K must NOT leak behind Quick Look.
        rt.key(KeyEvent::from(Key::Right));
        rt.key(KeyEvent::from(Key::Left));
        rt.key(KeyEvent::from(Key::Delete));
        rt.key(KeyEvent::from(Key::Backspace));
        rt.key(KeyEvent::from(Key::Function(2)));
        let ctrl_k = KeyEvent { key: Key::Command('k'), mods: Mods { ctrl: true, ..Mods::default() } };
        rt.key(ctrl_k.clone());
        rt.frame(1.0 / 60.0);

        let acts = emitted.lock().unwrap().clone();
        assert!(acts.contains(&FilesAction::View(FilesViewAction::QuickLookAction(QlRichAction::MediaSeekDelta(5_000)))));
        assert!(acts.contains(&FilesAction::View(FilesViewAction::QuickLookAction(QlRichAction::MediaSeekDelta(-5_000)))));
        assert!(!acts.iter().any(|a| matches!(a, FilesAction::FileOp(FilesFileOpAction::DeleteSelected { .. }))));
        assert!(!acts.iter().any(|a| matches!(a, FilesAction::Nav(FilesNavAction::GoUp(_)))));
        assert!(!rt.state.palette.open);

        // Closing Quick Look with Escape allows Ctrl+K to open Location Palette.
        rt.key(KeyEvent::from(Key::Escape));
        rt.frame(2.0 / 60.0);
        assert!(!rt.state.quick_look.visible);
        rt.key(ctrl_k);
        rt.frame(3.0 / 60.0);
        assert!(rt.state.palette.open);

        // Closing palette and opening ConfirmDelete dialog blocks Delete/Space bleed-through.
        rt.key(KeyEvent::from(Key::Escape));
        rt.update(|s, _| {
            s.dialog = FilesDialogState::ConfirmDelete {
                paths: vec!["C:\\a.txt".into()],
                permanent: false,
                dont_ask_again: false,
            };
        });
        rt.frame(4.0 / 60.0);
        emitted.lock().unwrap().clear();
        rt.key(KeyEvent::from(Key::Delete));
        rt.key(KeyEvent::from(Key::Text(" ".into())));
        rt.frame(5.0 / 60.0);
        assert!(emitted.lock().unwrap().is_empty());
    }
}
