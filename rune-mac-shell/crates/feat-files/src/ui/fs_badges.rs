//! Visual badges, offline error alert banners, streaming progress strip, and Finder-style
//! Tags sidebar section for NanoFiles Module 1 (FS) features.

use macos_kit::MacTheme;
use macos_kit::chrome::{MacSidebarItem, MacSidebarSection, SidebarRowDensity};
use macos_kit::icons::MacIcon;
use rune::{Color, El, TextStyle, col, el, icon, row, spacer, text};

use shell_ui::UiLocale;
use shell_ui::colors::FilesColors;
use shell_ui::i18n::files::files_strings;

use super::action::{FilesAction, FilesNavAction};
use super::model::{
    FilesCloudState, FilesEntryItem, FilesLoadErrorBanner, FilesTagColor, FilesTagDef,
    FilesVcsStatus,
};
use super::state::NanoFilesState;

const TAG_LOCATION_PREFIX: &str = "nanofiles:tag/";

/// Returns the default 7 macOS Finder-aligned tag definitions localized for `locale`.
#[must_use]
pub fn default_ui_tag_defs(locale: UiLocale) -> Vec<FilesTagDef> {
    let s = files_strings(locale);
    vec![
        FilesTagDef {
            id: "red".to_owned(),
            name: s.tag_red.to_owned(),
            color: FilesTagColor::Red,
        },
        FilesTagDef {
            id: "orange".to_owned(),
            name: s.tag_orange.to_owned(),
            color: FilesTagColor::Orange,
        },
        FilesTagDef {
            id: "yellow".to_owned(),
            name: s.tag_yellow.to_owned(),
            color: FilesTagColor::Yellow,
        },
        FilesTagDef {
            id: "green".to_owned(),
            name: s.tag_green.to_owned(),
            color: FilesTagColor::Green,
        },
        FilesTagDef {
            id: "blue".to_owned(),
            name: s.tag_blue.to_owned(),
            color: FilesTagColor::Blue,
        },
        FilesTagDef {
            id: "purple".to_owned(),
            name: s.tag_purple.to_owned(),
            color: FilesTagColor::Purple,
        },
        FilesTagDef {
            id: "gray".to_owned(),
            name: s.tag_gray.to_owned(),
            color: FilesTagColor::Gray,
        },
    ]
}

/// Resolves a semantic tag color onto its centralized [`FilesColors`] swatch.
#[inline]
pub fn tag_dot_color(color: FilesTagColor, colors: &FilesColors) -> Color {
    match color {
        FilesTagColor::Red => colors.tag_red,
        FilesTagColor::Orange => colors.tag_orange,
        FilesTagColor::Yellow => colors.tag_yellow,
        FilesTagColor::Green => colors.tag_green,
        FilesTagColor::Blue => colors.tag_blue,
        FilesTagColor::Purple => colors.tag_purple,
        FilesTagColor::Gray => colors.tag_gray,
    }
}

/// Resolves up to 3 display swatch colors for a file's attached tag IDs.
fn resolve_entry_tag_colors(
    tag_ids: &[String],
    defs: &[FilesTagDef],
    colors: &FilesColors,
) -> Vec<Color> {
    let mut out = Vec::new();
    for id in tag_ids.iter().take(3) {
        let color = defs
            .iter()
            .find(|d| d.id.eq_ignore_ascii_case(id))
            .map(|d| d.color)
            .unwrap_or_else(|| fallback_tag_color_for_id(id));
        out.push(tag_dot_color(color, colors));
    }
    out
}

fn fallback_tag_color_for_id(id: &str) -> FilesTagColor {
    if id.eq_ignore_ascii_case("red") {
        FilesTagColor::Red
    } else if id.eq_ignore_ascii_case("orange") {
        FilesTagColor::Orange
    } else if id.eq_ignore_ascii_case("yellow") {
        FilesTagColor::Yellow
    } else if id.eq_ignore_ascii_case("green") {
        FilesTagColor::Green
    } else if id.eq_ignore_ascii_case("blue") {
        FilesTagColor::Blue
    } else if id.eq_ignore_ascii_case("purple") {
        FilesTagColor::Purple
    } else {
        FilesTagColor::Gray
    }
}

/// Renders 1..=3 crisp macOS Finder color tag dots next to an entry filename.
pub(super) fn build_tag_dots(
    tag_ids: &[String],
    defs: &[FilesTagDef],
    colors: &FilesColors,
    active_selection: bool,
) -> Option<El> {
    if tag_ids.is_empty() {
        return None;
    }
    let swatches = resolve_entry_tag_colors(tag_ids, defs, colors);
    let ring = if active_selection {
        Color::WHITE.alpha(0.75)
    } else {
        colors.hairline
    };
    let mut dots = row().gap(3.0).center_y().a11y_hidden();
    for swatch in swatches {
        dots = dots.child(
            el().size(7.5, 7.5)
                .radius(3.75)
                .fill(swatch)
                .border(0.75, ring)
                .a11y_hidden(),
        );
    }
    Some(dots)
}

/// Renders the compact cloud placeholder state icon (`OnlineOnly`, `Pinned`, `Syncing`, `Error`).
pub(super) fn build_cloud_badge(
    cloud_state: FilesCloudState,
    locale: UiLocale,
    colors: &FilesColors,
    active_selection: bool,
) -> Option<El> {
    let s = files_strings(locale);
    let (glyph, color, help_text) = match cloud_state {
        FilesCloudState::Local | FilesCloudState::LocallyAvailable => return None,
        FilesCloudState::OnlineOnly => (&MacIcon::CLOUD, colors.cloud_online_fg, s.cloud_online_only),
        FilesCloudState::Pinned => (
            &MacIcon::CHECKMARK_CIRCLE,
            colors.cloud_pinned_fg,
            s.cloud_pinned,
        ),
        FilesCloudState::Syncing => (&MacIcon::REFRESH, colors.cloud_syncing_fg, s.cloud_syncing),
        FilesCloudState::Error => (
            &MacIcon::EXCLAMATION_TRIANGLE,
            colors.cloud_error_fg,
            s.cloud_error,
        ),
    };
    let tint = if active_selection {
        Color::WHITE.alpha(0.92)
    } else {
        color
    };
    Some(
        el().size(15.0, 15.0)
            .center()
            .help(help_text)
            .child(icon(glyph, 11.5).color(tint).a11y_hidden()),
    )
}

/// Renders a compact Git/SVN status pill (`M`, `A`, `?`, `!`, `D`) next to an entry filename.
pub(super) fn build_vcs_badge(
    status: FilesVcsStatus,
    colors: &FilesColors,
    active_selection: bool,
) -> Option<El> {
    let (letter, color) = match status {
        FilesVcsStatus::Modified => ("M", colors.vcs_modified_fg),
        FilesVcsStatus::Added => ("A", colors.vcs_added_fg),
        FilesVcsStatus::Untracked => ("?", colors.vcs_untracked_fg),
        FilesVcsStatus::Conflict => ("!", colors.vcs_conflict_fg),
        FilesVcsStatus::Deleted => ("D", colors.vcs_deleted_fg),
        FilesVcsStatus::None | FilesVcsStatus::Ignored | FilesVcsStatus::Clean => return None,
    };
    let fg = if active_selection { Color::WHITE } else { color };
    let bg = if active_selection {
        Color::WHITE.alpha(0.22)
    } else {
        colors.vcs_pill_bg
    };
    Some(
        el().h(15.0)
            .min_w(15.0)
            .px(4.0)
            .radius(4.0)
            .center()
            .fill(bg)
            .a11y_hidden()
            .child(text(letter).font(TextStyle::new(9.5, 700.0)).color(fg)),
    )
}

/// Combines tag dots, cloud badge, and VCS status badge for a List view row's name column.
pub(super) fn build_entry_inline_badges(
    entry: &FilesEntryItem,
    state: &NanoFilesState,
    colors: &FilesColors,
    active_selection: bool,
) -> Option<El> {
    let tags_el = build_tag_dots(&entry.tag_ids, &state.tag_defs, colors, active_selection);
    let cloud_el = build_cloud_badge(entry.cloud_state, state.locale, colors, active_selection);
    let vcs_el = build_vcs_badge(entry.vcs_status, colors, active_selection);
    if tags_el.is_none() && cloud_el.is_none() && vcs_el.is_none() {
        return None;
    }
    let mut cluster = row().gap(5.0).center_y();
    if let Some(el_tags) = tags_el {
        cluster = cluster.child(el_tags);
    }
    if let Some(el_cloud) = cloud_el {
        cluster = cluster.child(el_cloud);
    }
    if let Some(el_vcs) = vcs_el {
        cluster = cluster.child(el_vcs);
    }
    Some(cluster)
}

/// Compact badge cluster overlay rendered at the top-right corner of Grid view thumbnails.
pub(super) fn build_grid_entry_badges(
    entry: &FilesEntryItem,
    state: &NanoFilesState,
    colors: &FilesColors,
    active_selection: bool,
) -> Option<El> {
    let tags_el = build_tag_dots(&entry.tag_ids, &state.tag_defs, colors, active_selection);
    let cloud_el = build_cloud_badge(entry.cloud_state, state.locale, colors, active_selection);
    let vcs_el = build_vcs_badge(entry.vcs_status, colors, active_selection);
    if tags_el.is_none() && cloud_el.is_none() && vcs_el.is_none() {
        return None;
    }
    let mut strip = row()
        .gap(3.0)
        .px(4.0)
        .py(2.0)
        .radius(6.0)
        .center_y()
        .fill(colors.content_bg.alpha(0.86));
    if let Some(el_tags) = tags_el {
        strip = strip.child(el_tags);
    }
    if let Some(el_cloud) = cloud_el {
        strip = strip.child(el_cloud);
    }
    if let Some(el_vcs) = vcs_el {
        strip = strip.child(el_vcs);
    }
    Some(strip)
}

/// Liquid Glass offline SMB / directory load error banner with a prominent Retry button (`FS-P0-03`).
pub(super) fn build_load_error_banner(
    err: &FilesLoadErrorBanner,
    pane: usize,
    locale: UiLocale,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let s = files_strings(locale);
    let palette = theme.palette();
    let title = if err.is_network_offline {
        s.err_network_offline_title
    } else {
        s.err_dir_load_title
    };
    let glyph = if err.is_network_offline {
        &MacIcon::WIFI_SLASH
    } else {
        &MacIcon::EXCLAMATION_TRIANGLE
    };
    let retry_host = err.host.clone();
    let detail_line = if let Some(host) = &err.host {
        format!("{host} · {}", err.message)
    } else {
        err.message.clone()
    };

    row()
        .key(format!("nanofiles-load-error-banner-p{pane}"))
        .role("alert")
        .w_full()
        .px(12.0)
        .py(8.0)
        .gap(10.0)
        .center_y()
        .fill(colors.offline_banner_bg)
        .border(theme.hairline_dip(), colors.offline_banner_border)
        .child(
            icon(glyph, 16.0)
                .color(colors.offline_banner_fg)
                .a11y_hidden(),
        )
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(title)
                        .font(TextStyle::new(12.0, 620.0))
                        .color(colors.offline_banner_fg)
                        .truncate(),
                )
                .child(
                    text(detail_line)
                        .font(TextStyle::new(11.0, 440.0))
                        .color(palette.label_secondary)
                        .truncate(),
                ),
        )
        .child(spacer())
        .child(
            row()
                .key(format!("nanofiles-load-error-retry-p{pane}"))
                .role("button")
                .label(s.err_retry_btn)
                .h(24.0)
                .px(10.0)
                .gap(5.0)
                .radius(6.0)
                .center_y()
                .fill(colors.offline_banner_btn_bg)
                .hover(colors.offline_banner_btn_hover_bg)
                .border(theme.hairline_dip(), colors.offline_banner_border)
                .hit()
                .no_window_drag()
                .on_press(move |st: &mut NanoFilesState| {
                    st.dispatch(FilesAction::Nav(FilesNavAction::RetryOfflineHost {
                        pane,
                        host: retry_host.clone(),
                    }));
                })
                .child(
                    icon(&MacIcon::REFRESH, 11.5)
                        .color(colors.offline_banner_fg)
                        .a11y_hidden(),
                )
                .child(
                    text(s.err_retry_btn)
                        .font(TextStyle::new(11.5, 580.0))
                        .color(colors.offline_banner_fg),
                ),
        )
}

/// Subtle progressive loading strip displayed while `DirSnapshotChunk` batches continue streaming.
pub(super) fn build_streaming_indicator(
    locale: UiLocale,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let s = files_strings(locale);
    let palette = theme.palette();
    row()
        .key("nanofiles-streaming-indicator")
        .w_full()
        .h(24.0)
        .px(12.0)
        .gap(6.0)
        .center_y()
        .fill(colors.status_pill_bg)
        .child(
            icon(&MacIcon::REFRESH, 11.0)
                .color(theme.accent_color())
                .a11y_hidden(),
        )
        .child(
            text(s.streaming_loading_hint)
                .font(TextStyle::new(11.0, 500.0))
                .color(palette.label_secondary),
        )
}

/// Builds the macOS Finder-style `Tags` sidebar section displaying the 7 color tag filters.
pub(super) fn build_tags_sidebar_section(
    state: &NanoFilesState,
    active_path: &str,
    first: bool,
    _theme: &MacTheme,
    colors: &FilesColors,
) -> Option<MacSidebarSection> {
    if state.tag_defs.is_empty() {
        return None;
    }
    let s = files_strings(state.locale);
    let mut section = MacSidebarSection::new(s.section_tags)
        .key("nanofiles-sec-tags")
        .first_section(first)
        .reveal_chevron(false);

    for tag in &state.tag_defs {
        let nav_uri = format!("{TAG_LOCATION_PREFIX}{}", tag.id);
        let selected = active_path.eq_ignore_ascii_case(&nav_uri);
        let dot_color = tag_dot_color(tag.color, colors);
        let dot = el()
            .size(16.0, 16.0)
            .center()
            .a11y_hidden()
            .child(
                el().size(10.0, 10.0)
                    .radius(5.0)
                    .fill(dot_color)
                    .border(0.75, colors.hairline)
                    .a11y_hidden(),
            );
        let item = MacSidebarItem::new(format!("nanofiles-sb-tag-{}", tag.id), &tag.name)
            .leading(dot)
            .selected(selected)
            .density(SidebarRowDensity::Medium)
            .window_active(state.window_active)
            .on_select(move |st: &mut NanoFilesState| {
                st.dismiss_popups();
                let pane = st.active_pane;
                st.dispatch(FilesAction::Nav(FilesNavAction::Navigate(
                    pane,
                    nav_uri.clone(),
                )));
            });
        section = section.item(item);
    }
    Some(section)
}
