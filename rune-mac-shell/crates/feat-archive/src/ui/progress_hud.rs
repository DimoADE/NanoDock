//! Standalone top-right Liquid Glass Silent Operation HUD (`progress_hud_view`) for quick
//! extract/compress operations.
//!
//! Renders a compact floating card aligned with NanoDock's top-right system notification lane:
//! - Genuine macOS 26 Liquid Glass material (`SurfaceMaterial::popover` with `LiquidGlass` mode +
//!   tinted specular refraction over live DirectComposition `HostBackdrop`), collapsing cleanly to
//!   a high-contrast matte surface under Reduce Transparency.
//! - Content-adaptive floating card height (`132pt` running/paused, `110pt` completed/failed)
//!   surrounded by a generous `36pt` transparent shadow breathing margin so all four `20pt`
//!   continuous corners and drop shadows stay intact without ever clipping the bottom edge.
//! - State-driven primary headline (`智能解压中…` → `已暂停解压` / `解压完成` / `解压失败`) and
//!   compact completed footer (`summary` + capsule `打开目标文件夹` CTA).

use macos_kit::icons::MacIcon;
use macos_kit::tokens::MacAccent;
use macos_kit::{MacTextStyleExt, MacTheme};
use rune::{Color, Cx, El, TextStyle, Tx, col, el, icon, row, spacer, text};
use shell_ui::colors::{
    FloatingElevation, GlassMaterialVariant, apply_floating_elevation_shadow,
    apply_popover_dual_hairline_bezel_with_accessibility, fg_primary, fg_secondary,
};
use shell_ui::i18n::archive::{ArchiveStrings, archive_strings};
use shell_ui::surface_material::{
    GlobalMaterialMode, GlobalSurfaceStyle, SurfaceMaterial, SurfaceShadow,
};

use super::model::{
    ArchiveAction, NANOARCHIVE_HUD_CARD_WIDTH_DIP, NANOARCHIVE_HUD_RADIUS_DIP,
    NANOARCHIVE_HUD_SHADOW_MARGIN_DIP, ProgressHudKind, ProgressHudState, ProgressHudStatus,
    hud_card_height_dip,
};

const CARD_PAD_X_DIP: f32 = 14.0;
const CARD_PAD_Y_DIP: f32 = 13.0;
const PROGRESS_TRACK_W_DIP: f32 = NANOARCHIVE_HUD_CARD_WIDTH_DIP - CARD_PAD_X_DIP * 2.0;

/// Builds the floating top-right Liquid Glass Silent Operation Progress HUD card anchored inside
/// its `36pt` transparent shadow breathing margin.
pub fn progress_hud_view(state: &ProgressHudState, cx: &mut Cx<ProgressHudState>) -> El {
    let dpi_scale = cx.env().scale.max(0.5);
    let theme = MacTheme {
        dark: state.dark,
        dpi_scale,
        reduce_transparency: state.reduce_transparency,
        ..Default::default()
    };
    let s = archive_strings(state.locale);
    let (glyph, tint) = resolve_status_badge(state, &theme);

    let card_h = hud_card_height_dip(state.status);
    let top_row = build_hud_header(state, glyph, tint, s, &theme);
    let mut inner = col()
        .key("archive-hud-card")
        .w_full()
        .h_full()
        .px(CARD_PAD_X_DIP)
        .py(CARD_PAD_Y_DIP)
        .gap(10.0)
        .radius(NANOARCHIVE_HUD_RADIUS_DIP)
        .continuous_corners()
        .clip_rounded(NANOARCHIVE_HUD_RADIUS_DIP)
        .window_drag()
        .child(top_row);

    match state.status {
        ProgressHudStatus::Running | ProgressHudStatus::Paused => {
            inner = inner.child(build_running_progress_zone(state, s, &theme));
        }
        ProgressHudStatus::Completed => {
            inner = inner
                .child(build_hairline_divider(&theme))
                .child(build_completed_footer(state, s, &theme));
        }
        ProgressHudStatus::Failed => {
            inner = inner
                .child(build_hairline_divider(&theme))
                .child(build_failed_footer(state, s, &theme));
        }
    }

    let base_shell = el()
        .key("archive-hud-glass-shell")
        .absolute(
            NANOARCHIVE_HUD_SHADOW_MARGIN_DIP,
            NANOARCHIVE_HUD_SHADOW_MARGIN_DIP,
        )
        .size(NANOARCHIVE_HUD_CARD_WIDTH_DIP, card_h)
        .radius(NANOARCHIVE_HUD_RADIUS_DIP)
        .continuous_corners();

    let style = GlobalSurfaceStyle::default()
        .with_mode(GlobalMaterialMode::LiquidGlass)
        .with_tinted(true);

    let mut glass = SurfaceMaterial::popover(
        GlassMaterialVariant::NotificationBanner,
        style,
        theme.dark,
        theme.reduce_transparency,
    )
    .with_dpi_scale(theme.dpi_scale)
    .with_shadow(SurfaceShadow::None)
    .apply(base_shell);
    glass = apply_floating_elevation_shadow(glass, FloatingElevation::Panel, theme.dark);

    if theme.reduce_transparency {
        glass = apply_popover_dual_hairline_bezel_with_accessibility(
            glass,
            theme.dpi_scale,
            theme.dark,
            true,
        );
    }

    el().key("archive-hud-root")
        .w_full()
        .h_full()
        .fill(Color::TRANSPARENT)
        .child(glass.child(inner))
}

fn resolve_status_badge(state: &ProgressHudState, theme: &MacTheme) -> (&'static rune::Icon, Color) {
    match state.status {
        ProgressHudStatus::Running => {
            let icon = match state.kind {
                ProgressHudKind::Compress => &MacIcon::ARCHIVE_BOX,
                _ => &MacIcon::ARCHIVE_EXTRACT,
            };
            (icon, theme.accent_color())
        }
        ProgressHudStatus::Paused => (
            &MacIcon::PAUSE_CIRCLE,
            MacAccent::Orange.color(theme.dark, theme.high_contrast),
        ),
        ProgressHudStatus::Completed => (
            &MacIcon::CHECKMARK_CIRCLE,
            MacAccent::Green.color(theme.dark, theme.high_contrast),
        ),
        ProgressHudStatus::Failed => (
            &MacIcon::EXCLAMATION_TRIANGLE,
            MacAccent::Red.color(theme.dark, theme.high_contrast),
        ),
    }
}

fn build_hud_header(
    state: &ProgressHudState,
    glyph: &'static rune::Icon,
    tint: Color,
    s: &ArchiveStrings,
    theme: &MacTheme,
) -> El {
    let primary = fg_primary(theme.dark);
    let secondary = if theme.reduce_transparency {
        fg_primary(theme.dark).alpha(0.76)
    } else {
        fg_secondary(theme.dark)
    };
    let headline = state.resolved_title(s);

    row()
        .w_full()
        .gap(11.0)
        .center_y()
        .child(
            el().size(36.0, 36.0)
                .radius(11.0)
                .continuous_corners()
                .fill(tint.alpha(if theme.dark { 0.24 } else { 0.14 }))
                .border(1.0, tint.alpha(if theme.dark { 0.34 } else { 0.24 }))
                .center()
                .child(icon(glyph, 17.0).color(tint).a11y_hidden()),
        )
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(headline)
                        .key("archive-hud-title")
                        .font(TextStyle::new(13.5, 640.0))
                        .color(primary)
                        .truncate(),
                )
                .child(
                    text(&state.archive_name)
                        .key("archive-hud-subtitle")
                        .font(TextStyle::new(11.8, 450.0))
                        .color(secondary)
                        .truncate(),
                ),
        )
        .child(build_header_controls(state, s, theme))
}

fn build_header_controls(
    state: &ProgressHudState,
    s: &ArchiveStrings,
    theme: &MacTheme,
) -> El {
    let primary = fg_primary(theme.dark);
    let secondary = fg_secondary(theme.dark);
    let pill_bg = if theme.dark {
        Color::WHITE.alpha(0.11)
    } else {
        Color::BLACK.alpha(0.06)
    };
    let pill_hover = if theme.dark {
        Color::WHITE.alpha(0.19)
    } else {
        Color::BLACK.alpha(0.12)
    };
    let pill_border = if theme.dark {
        Color::WHITE.alpha(0.12)
    } else {
        Color::BLACK.alpha(0.06)
    };
    let tid = state.task_id;

    let mut controls = row().gap(5.0).center_y().no_window_drag();
    if matches!(
        state.status,
        ProgressHudStatus::Running | ProgressHudStatus::Paused
    ) {
        let paused = state.status == ProgressHudStatus::Paused;
        controls = controls
            .child(
                el().key("archive-hud-pause-resume")
                    .role("button")
                    .label(if paused { s.resume } else { s.pause })
                    .size(24.0, 24.0)
                    .radius(12.0)
                    .center()
                    .fill(pill_bg)
                    .border(1.0, pill_border)
                    .hover(pill_hover)
                    .hit()
                    .on_press(move |st: &mut ProgressHudState| {
                        if st.status == ProgressHudStatus::Paused {
                            st.status = ProgressHudStatus::Running;
                            st.emit(ArchiveAction::QueueResume(tid));
                        } else {
                            st.status = ProgressHudStatus::Paused;
                            st.emit(ArchiveAction::QueuePause(tid));
                        }
                    })
                    .child(
                        icon(
                            if paused { &MacIcon::PLAY } else { &MacIcon::PAUSE },
                            10.5,
                        )
                        .color(primary)
                        .a11y_hidden(),
                    ),
            )
            .child(
                el().key("archive-hud-cancel")
                    .role("button")
                    .label(s.cancel)
                    .size(24.0, 24.0)
                    .radius(12.0)
                    .center()
                    .fill(pill_bg)
                    .border(1.0, pill_border)
                    .hover(pill_hover)
                    .hit()
                    .on_press(move |st: &mut ProgressHudState| {
                        st.emit(ArchiveAction::QueueCancel(tid));
                    })
                    .child(icon(&MacIcon::XMARK, 10.0).color(secondary).a11y_hidden()),
            );
    } else {
        controls = controls.child(
            el().key("archive-hud-close")
                .role("button")
                .label(s.hud_close_label)
                .size(24.0, 24.0)
                .radius(12.0)
                .center()
                .fill(pill_bg)
                .border(1.0, pill_border)
                .hover(pill_hover)
                .hit()
                .on_press(move |st: &mut ProgressHudState, tx: &mut Tx| {
                    st.emit(ArchiveAction::HudClose(tid));
                    tx.close_window();
                })
                .child(icon(&MacIcon::XMARK, 10.0).color(secondary).a11y_hidden()),
        );
    }
    controls
}

fn build_running_progress_zone(
    state: &ProgressHudState,
    s: &ArchiveStrings,
    theme: &MacTheme,
) -> El {
    let primary = fg_primary(theme.dark);
    let secondary = if theme.reduce_transparency {
        fg_primary(theme.dark).alpha(0.76)
    } else {
        fg_secondary(theme.dark)
    };
    let frac = state.progress.clamp(0.0, 1.0);
    let pct = format!("{:.0}%", (frac * 100.0).round());
    let paused = state.status == ProgressHudStatus::Paused;

    let file_row = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            text(&state.current_file)
                .font(TextStyle::new(11.5, 450.0))
                .color(secondary)
                .truncate()
                .grow(1.0)
                .shrink(),
        )
        .child(
            text(pct)
                .font(TextStyle::new(11.5, 620.0).tabular_nums())
                .color(primary),
        );

    let track_bg = if theme.dark {
        Color::WHITE.alpha(0.14)
    } else {
        Color::BLACK.alpha(0.09)
    };
    let bar_tint = if paused {
        MacAccent::Orange.color(theme.dark, theme.high_contrast)
    } else {
        theme.accent_color()
    };
    let fill_w = if frac <= 0.001 {
        0.0
    } else {
        (PROGRESS_TRACK_W_DIP * frac).clamp(5.0, PROGRESS_TRACK_W_DIP)
    };
    let mut track = row()
        .key("archive-hud-progress")
        .w_full()
        .h(5.0)
        .radius(2.5)
        .clip_rounded(2.5)
        .fill(track_bg);
    if fill_w > 0.0 {
        track = track.child(el().w(fill_w).h(5.0).radius(2.5).fill(bar_tint));
    }

    let left_meta = build_running_left_meta(state, paused, s);
    let right_meta = if paused {
        s.hud_paused_hint.to_owned()
    } else {
        state.eta_label.clone()
    };

    let footer = row()
        .key("archive-hud-running-footer")
        .w_full()
        .center_y()
        .child(
            text(left_meta)
                .font(TextStyle::new(11.0, 480.0).tabular_nums())
                .color(secondary)
                .truncate()
                .grow(1.0)
                .shrink(),
        )
        .child(
            text(right_meta)
                .font(TextStyle::new(11.0, 480.0).tabular_nums())
                .color(secondary),
        );

    col().w_full().gap(6.0).child(file_row).child(track).child(footer)
}

fn build_running_left_meta(state: &ProgressHudState, paused: bool, s: &ArchiveStrings) -> String {
    let items_part = if state.total_items > 0 {
        format!(
            "{} / {} {}",
            state.processed_items.min(state.total_items),
            state.total_items,
            s.items_unit
        )
    } else {
        String::new()
    };
    if paused {
        if !items_part.is_empty() {
            format!("{} · {items_part}", s.pause)
        } else {
            s.pause.to_owned()
        }
    } else if !state.speed_label.is_empty() && !items_part.is_empty() {
        format!("{} · {items_part}", state.speed_label)
    } else if !state.speed_label.is_empty() {
        state.speed_label.clone()
    } else {
        items_part
    }
}

fn build_hairline_divider(theme: &MacTheme) -> El {
    let line_color = if theme.dark {
        Color::WHITE.alpha(0.10)
    } else {
        Color::BLACK.alpha(0.08)
    };
    el().w_full().h(theme.hairline_dip()).fill(line_color)
}

fn build_completed_footer(
    state: &ProgressHudState,
    s: &ArchiveStrings,
    theme: &MacTheme,
) -> El {
    let secondary = if theme.reduce_transparency {
        fg_primary(theme.dark).alpha(0.78)
    } else {
        fg_secondary(theme.dark)
    };
    let summary = state.completed_summary(s);
    let accent = theme.accent_color();
    let dir = state.output_dir.clone();

    row()
        .key("archive-hud-completed-footer")
        .w_full()
        .gap(10.0)
        .center_y()
        .no_window_drag()
        .child(
            row()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(5.0)
                .center_y()
                .child(icon(&MacIcon::FOLDER, 12.5).color(secondary).a11y_hidden())
                .child(
                    text(summary)
                        .key("archive-hud-completed-summary")
                        .font(TextStyle::new(11.5, 480.0).tabular_nums())
                        .color(secondary)
                        .truncate()
                        .grow(1.0)
                        .shrink(),
                ),
        )
        .child(
            el().key("archive-hud-reveal-btn")
                .role("button")
                .label(s.open_folder)
                .h(26.0)
                .px(12.0)
                .radius(13.0)
                .continuous_corners()
                .center()
                .fill(accent)
                .hover(accent.mix(Color::WHITE, 0.12))
                .border(0.75, Color::WHITE.alpha(if theme.dark { 0.22 } else { 0.28 }))
                .hit()
                .on_press(move |st: &mut ProgressHudState| {
                    st.emit(ArchiveAction::QueueRevealFolder(dir.clone()));
                })
                .child(
                    text(s.open_folder)
                        .font(TextStyle::new(11.5, 600.0))
                        .color(Color::WHITE),
                ),
        )
}

fn build_failed_footer(state: &ProgressHudState, s: &ArchiveStrings, theme: &MacTheme) -> El {
    let err = state
        .error_message
        .as_deref()
        .filter(|m| !m.trim().is_empty())
        .unwrap_or(s.dialog_test_failed);
    let err_color = MacAccent::Red.color(theme.dark, theme.high_contrast);
    let primary = fg_primary(theme.dark);
    let btn_bg = if theme.dark {
        Color::WHITE.alpha(0.12)
    } else {
        Color::BLACK.alpha(0.07)
    };
    let btn_hover = if theme.dark {
        Color::WHITE.alpha(0.20)
    } else {
        Color::BLACK.alpha(0.13)
    };
    let btn_border = if theme.dark {
        Color::WHITE.alpha(0.14)
    } else {
        Color::BLACK.alpha(0.08)
    };
    let tid = state.task_id;

    row()
        .key("archive-hud-failed-footer")
        .w_full()
        .gap(10.0)
        .center_y()
        .no_window_drag()
        .child(
            text(err)
                .font(TextStyle::new(11.5, 520.0))
                .color(err_color)
                .truncate()
                .grow(1.0)
                .shrink(),
        )
        .child(spacer())
        .child(
            el().key("archive-hud-failed-close-btn")
                .role("button")
                .label(s.hud_close_label)
                .h(25.0)
                .px(11.0)
                .radius(12.5)
                .continuous_corners()
                .center()
                .fill(btn_bg)
                .border(1.0, btn_border)
                .hover(btn_hover)
                .hit()
                .on_press(move |st: &mut ProgressHudState, tx: &mut Tx| {
                    st.emit(ArchiveAction::HudClose(tid));
                    tx.close_window();
                })
                .child(
                    text(s.hud_close_label)
                        .font(TextStyle::new(11.5, 560.0))
                        .color(primary),
                ),
        )
}
