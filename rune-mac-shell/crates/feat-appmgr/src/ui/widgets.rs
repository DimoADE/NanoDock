//! Shared Liquid Glass micro-widgets for NanoAppManager (app badges, semantic pills,
//! tri-color storage bar, grouped macOS cards, and page filter chips).

use macos_kit::controls::{ButtonRole, MacButton};
use macos_kit::icons::MacIcon;
use macos_kit::tokens::{ControlSize, MacAccent};
use macos_kit::{MacTextStyleExt, MacTheme};
use rune::{Color, El, Icon, SurfaceFit, TextStyle, col, el, icon, row, spacer, text};
use shell_ui::colors::{FilesColors, MonitorPalette, warning_amber_for};

use super::i18n::AppMgrStrings;
use super::model::{AppBrandTone, AppEntry, DataPathKind, format_mb};
use super::state::NanoAppManagerState;

/// Semantic visual tone for compact status pills.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PillTone {
    Neutral,
    Accent,
    Ok,
    Warn,
    Danger,
}

/// Resolves the brand accent color for an app vector badge using `MacAccent` tokens.
pub fn brand_tone_color(tone: AppBrandTone, theme: &MacTheme) -> Color {
    let accent = match tone {
        AppBrandTone::Blue => MacAccent::Blue,
        AppBrandTone::Green => MacAccent::Green,
        AppBrandTone::Indigo => MacAccent::Indigo,
        AppBrandTone::Red => MacAccent::Red,
        AppBrandTone::Yellow => MacAccent::Yellow,
        AppBrandTone::Purple => MacAccent::Purple,
        AppBrandTone::Slate => MacAccent::Gray,
        AppBrandTone::Orange => MacAccent::Orange,
        AppBrandTone::Amber => MacAccent::Orange,
    };
    accent.color(theme.dark, theme.high_contrast)
}

/// Resolves the vector glyph used inside an app's squircle icon badge.
pub fn brand_tone_icon(app: &AppEntry) -> &'static Icon {
    if app.broken {
        return &MacIcon::EXCLAMATION_TRIANGLE;
    }
    match app.brand_tone {
        AppBrandTone::Blue => &MacIcon::TERMINAL,
        AppBrandTone::Green => &MacIcon::APP_BADGE,
        AppBrandTone::Indigo => &MacIcon::SPEAKER_WAVE,
        AppBrandTone::Red => &MacIcon::DOC,
        AppBrandTone::Yellow => &MacIcon::SPARKLES,
        AppBrandTone::Purple => &MacIcon::OPTICAL_LENS,
        AppBrandTone::Slate => &MacIcon::TERMINAL,
        AppBrandTone::Orange => &MacIcon::SEARCH,
        AppBrandTone::Amber => &MacIcon::EXCLAMATION_TRIANGLE,
    }
}

/// Renders the real application icon when extracted, falling back to a macOS squircle vector badge.
pub fn app_brand_badge(app: &AppEntry, large: bool, theme: &MacTheme) -> El {
    let (size, radius, glyph_size) = if large {
        (44.0, 11.0, 22.0)
    } else {
        (32.0, 8.5, 16.0)
    };
    if let Some(ref px) = app.icon_pixels {
        let icon_radius = if large { 9.0 } else { 7.0 };
        return el()
            .size(size, size)
            .radius(icon_radius)
            .continuous_corners()
            .clip_rounded(icon_radius)
            .pixels_fit(px, SurfaceFit::Fit)
            .a11y_hidden();
    }
    let bg = brand_tone_color(app.brand_tone, theme);
    let fg = if app.brand_tone == AppBrandTone::Yellow {
        Color::BLACK.alpha(0.86)
    } else {
        Color::WHITE
    };
    el().size(size, size)
        .radius(radius)
        .continuous_corners()
        .fill(bg)
        .border(theme.hairline_dip(), Color::WHITE.alpha(if theme.dark { 0.20 } else { 0.34 }))
        .center()
        .child(icon(brand_tone_icon(app), glyph_size).color(fg).a11y_hidden())
}

/// Renders a compact capsule status pill (e.g. Running, Blocked, Moved to D:).
pub fn status_pill(
    label: &str,
    glyph: Option<&'static Icon>,
    tone: PillTone,
    theme: &MacTheme,
    mon: &MonitorPalette,
) -> El {
    let (bg, fg) = pill_colors(tone, theme, mon);
    let mut r = row()
        .h(20.0)
        .px(7.0)
        .gap(4.0)
        .radius(10.0)
        .continuous_corners()
        .fill(bg)
        .center_y();
    if let Some(ic) = glyph {
        r = r.child(icon(ic, 10.5).color(fg).a11y_hidden());
    }
    r.child(
        text(label)
            .font(TextStyle::new(10.5, 600.0).tabular_nums())
            .color(fg),
    )
}

fn pill_colors(tone: PillTone, theme: &MacTheme, mon: &MonitorPalette) -> (Color, Color) {
    let p = theme.palette();
    match tone {
        PillTone::Neutral => (p.fill_tertiary, p.label_secondary),
        PillTone::Accent => (mon.chip_active_bg, mon.chip_active_fg),
        PillTone::Ok => (mon.eco_qos_bg, mon.eco_qos_green),
        PillTone::Warn => (mon.suspended_bg, mon.suspended_amber),
        PillTone::Danger => (mon.high_load_bg, mon.high_load_red),
    }
}

/// Returns the semantic color for a storage segment (`App`, `Data`, `Cache`).
pub fn storage_segment_color(kind: DataPathKind, theme: &MacTheme, mon: &MonitorPalette) -> Color {
    match kind {
        DataPathKind::App => theme.accent_color(),
        DataPathKind::Data => MacAccent::Teal.color(theme.dark, theme.high_contrast),
        DataPathKind::Cache => mon.disk_write,
    }
}

/// Renders a section heading row above a grouped card, with optional trailing control.
pub fn section_header(title: &str, trailing: Option<El>, theme: &MacTheme) -> El {
    let mut r = row().w_full().pb(6.0).center_y().child(
        text(title)
            .font(TextStyle::new(11.5, 640.0))
            .color(theme.palette().label_secondary),
    );
    if let Some(end) = trailing {
        r = r.child(spacer()).child(end);
    }
    r
}

/// Wraps grouped rows into a macOS Settings-style rounded translucent card.
pub fn group_card(key: impl Into<String>, rows: Vec<El>, theme: &MacTheme, colors: &FilesColors, mon: &MonitorPalette) -> El {
    let mut card = col()
        .key(key)
        .w_full()
        .radius(12.0)
        .continuous_corners()
        .clip_rounded(12.0)
        .fill(mon.card_fill)
        .border(theme.hairline_dip(), mon.card_border);
    let len = rows.len();
    for (idx, item) in rows.into_iter().enumerate() {
        card = card.child(item);
        if idx + 1 < len {
            card = card.child(
                el().w_full()
                    .h(theme.hairline_dip())
                    .fill(colors.hairline)
                    .a11y_hidden(),
            );
        }
    }
    card
}

/// Builds a standard two-side row inside a `group_card`.
pub fn group_row(key: impl Into<String>, left: El, right: El) -> El {
    row()
        .key(key)
        .w_full()
        .px(14.0)
        .py(11.0)
        .gap(12.0)
        .center_y()
        .child(left)
        .child(spacer())
        .child(right)
}

/// Builds the tri-color Storage Breakdown card (`App` / `Data` / `Cache`) with optional
/// inline quick actions (`Clean Cache` + `Move to D:`).
pub fn storage_bar_card(
    app: &AppEntry,
    with_actions: bool,
    s: &AppMgrStrings,
    theme: &MacTheme,
    mon: &MonitorPalette,
) -> El {
    let p = theme.palette();
    let total = app.total_mb().max(1) as f32;
    let w_app = if app.app_mb > 0 { ((app.app_mb as f32) / total).max(0.05) } else { 0.0 };
    let w_data = if app.data_mb > 0 { ((app.data_mb as f32) / total).max(0.05) } else { 0.0 };
    let w_cache = if app.cache_mb > 0 { ((app.cache_mb as f32) / total).max(0.05) } else { 0.0 };

    let c_app = storage_segment_color(DataPathKind::App, theme, mon);
    let c_data = storage_segment_color(DataPathKind::Data, theme, mon);
    let c_cache = storage_segment_color(DataPathKind::Cache, theme, mon);

    let mut bar = row()
        .w_full()
        .h(8.0)
        .gap(2.0)
        .radius(4.0)
        .clip_rounded(4.0)
        .fill(mon.chart_track);
    if w_app > 0.0 {
        bar = bar.child(el().grow(w_app).h_full().fill(c_app));
    }
    if w_data > 0.0 {
        bar = bar.child(el().grow(w_data).h_full().fill(c_data));
    }
    if w_cache > 0.0 {
        bar = bar.child(el().grow(w_cache).h_full().fill(c_cache));
    }

    let legend = row()
        .gap(12.0)
        .center_y()
        .child(legend_dot_item(c_app, &format!("{} {}", s.seg_app, format_mb(app.app_mb)), theme))
        .child(legend_dot_item(c_data, &format!("{} {}", s.seg_data, format_mb(app.data_mb)), theme))
        .child(legend_dot_item(c_cache, &format!("{} {}", s.seg_cache, format_mb(app.cache_mb)), theme));

    let mut bottom = row().w_full().gap(8.0).center_y().child(legend).child(spacer());
    if with_actions {
        bottom = bottom.child(build_storage_quick_actions(app, s, theme));
    }

    col()
        .key(format!("appmgr-storage-card-{}", app.id))
        .w_full()
        .px(14.0)
        .py(12.0)
        .gap(10.0)
        .radius(12.0)
        .continuous_corners()
        .fill(mon.card_fill)
        .border(theme.hairline_dip(), mon.card_border)
        .child(
            row()
                .w_full()
                .center_y()
                .child(text(s.disk_usage).font(TextStyle::new(12.5, 620.0)).color(p.label_primary))
                .child(spacer())
                .child(
                    text(format_mb(app.total_mb()))
                        .font(TextStyle::new(14.0, 680.0).tabular_nums())
                        .color(p.label_primary),
                ),
        )
        .child(bar)
        .child(bottom)
}

fn build_storage_quick_actions(app: &AppEntry, s: &AppMgrStrings, theme: &MacTheme) -> El {
    let mut acts = row().gap(6.0).center_y();
    if app.cache_mb > 0 {
        let id_clean = app.id.clone();
        acts = acts.child(
            MacButton::new(s.clean_cache)
                .key(format!("appmgr-ov-clean-cache-{}", app.id))
                .icon(&MacIcon::BROOM_CLEAN)
                .size(ControlSize::Small)
                .on_press(move |st: &mut NanoAppManagerState| st.clean_app_cache(&id_clean))
                .build(theme),
        );
    }
    if !app.broken {
        let id_mig = app.id.clone();
        let lbl = if app.migrated_to.is_some() {
            s.already_migrated
        } else {
            s.move_to_d_drive
        };
        acts = acts.child(
            MacButton::new(lbl)
                .key(format!("appmgr-ov-migrate-{}", app.id))
                .icon(&MacIcon::ARROW_MOVE_DISK)
                .size(ControlSize::Small)
                .role(if app.migrated_to.is_some() {
                    ButtonRole::Tinted
                } else {
                    ButtonRole::Default
                })
                .on_press(move |st: &mut NanoAppManagerState| st.open_migrate_sheet(&id_mig))
                .build(theme),
        );
    }
    acts
}

fn legend_dot_item(dot_color: Color, label: &str, theme: &MacTheme) -> El {
    row()
        .gap(5.0)
        .center_y()
        .child(el().size(7.0, 7.0).radius(2.0).fill(dot_color).a11y_hidden())
        .child(
            text(label)
                .font(TextStyle::new(11.0, 500.0).tabular_nums())
                .color(theme.palette().label_secondary),
        )
}

/// Small page-level filter chip (strictly for secondary pages like Startup and Privacy;
/// never used in the middle App List toolbar).
pub fn page_filter_chip(
    key: impl Into<String>,
    label: &str,
    active: bool,
    on_press: impl Fn(&mut NanoAppManagerState) + 'static,
    theme: &MacTheme,
    mon: &MonitorPalette,
) -> El {
    let p = theme.palette();
    let bg = if active { mon.chip_active_bg } else { p.fill_tertiary };
    let fg = if active { mon.chip_active_fg } else { p.label_secondary };
    let border = if active { mon.chip_active_border } else { Color::TRANSPARENT };
    row()
        .key(key)
        .role("button")
        .label(label)
        .h(25.0)
        .px(10.0)
        .radius(12.5)
        .continuous_corners()
        .center()
        .fill(bg)
        .border(theme.hairline_dip(), border)
        .hover(if active { bg } else { mon.neutral_hover })
        .hit()
        .on_press(on_press)
        .child(text(label).font(TextStyle::new(11.5, 560.0)).color(fg))
}

/// Warning amber helper for broken/protected badges.
#[inline]
pub fn warn_accent(theme: &MacTheme) -> Color {
    warning_amber_for(theme.dark)
}
