//! 28pt Explorer bottom bar: clickable archive breadcrumbs, selection summary, and savings stats.

use std::collections::HashSet;

use macos_kit::icons::MacIcon;
use macos_kit::{MacTextStyleExt, MacTheme};
use rune::{El, TextStyle, col, el, icon, row, spacer, text};
use shell_ui::colors::FilesColors;
use shell_ui::i18n::archive::archive_strings;

use super::model::{ARCHIVE_BOTTOM_BAR_HEIGHT_DIP, ArchiveTabState, format_bytes};
use super::state::NanoArchiveState;

/// Builds the 28pt bottom breadcrumb and compression statistics bar.
pub fn build_bottom_bar(
    state: &NanoArchiveState,
    tab: &ArchiveTabState,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let s = archive_strings(state.locale);
    let palette = theme.palette();

    let breadcrumbs = build_breadcrumbs(tab, theme, colors);
    let sel_summary = build_selection_summary(tab, s.selected_prefix, s.items_unit, theme);

    let file_count = tab.entries.iter().filter(|e| !e.is_dir).count();
    let stats_text = format!(
        "{file_count} {} · {} → {} · {} {:.1}%",
        s.items_unit,
        format_bytes(tab.total_uncompressed),
        format_bytes(tab.total_packed),
        s.saved_label,
        tab.total_savings_pct()
    );

    col()
        .key("archive-bottom-bar-wrap")
        .w_full()
        .child(
            el().w_full()
                .h(theme.hairline_dip())
                .fill(colors.hairline)
                .a11y_hidden(),
        )
        .child(
            row()
                .key("archive-bottom-bar")
                .w_full()
                .h(ARCHIVE_BOTTOM_BAR_HEIGHT_DIP)
                .px(12.0)
                .gap(10.0)
                .center_y()
                .fill(colors.bottom_bar_bg)
                .child(breadcrumbs)
                .child(spacer())
                .children(sel_summary)
                .child(
                    text(stats_text)
                        .font(TextStyle::new(11.5, 480.0).tabular_nums())
                        .color(palette.label_secondary)
                        .truncate(),
                ),
        )
}

fn build_breadcrumbs(tab: &ArchiveTabState, theme: &MacTheme, colors: &FilesColors) -> El {
    let palette = theme.palette();
    let mut crumbs = row()
        .key("archive-breadcrumbs")
        .gap(3.0)
        .center_y()
        .shrink()
        .min_w(0.0)
        .child(
            row()
                .key("archive-crumb-root")
                .role("button")
                .label(&tab.title)
                .h(20.0)
                .px(5.0)
                .gap(4.0)
                .radius(5.0)
                .center_y()
                .hover(colors.breadcrumb_hover_bg)
                .hit()
                .on_press(|st: &mut NanoArchiveState| {
                    st.select_tree_dir(String::new());
                })
                .child(
                    icon(&MacIcon::ARCHIVE_BOX, 11.5)
                        .color(colors.icon_archive)
                        .a11y_hidden(),
                )
                .child(
                    text(&tab.title)
                        .font(TextStyle::new(
                            11.5,
                            if tab.current_dir.is_empty() { 600.0 } else { 460.0 },
                        ))
                        .color(if tab.current_dir.is_empty() {
                            palette.label_primary
                        } else {
                            palette.label_secondary
                        })
                        .truncate(),
                ),
        );

    let mut acc = String::new();
    let parts: Vec<&str> = tab
        .current_dir
        .split('/')
        .filter(|seg| !seg.is_empty())
        .collect();
    for (idx, seg) in parts.iter().enumerate() {
        if !acc.is_empty() {
            acc.push('/');
        }
        acc.push_str(seg);
        let nav = acc.clone();
        let is_last = idx + 1 == parts.len();
        crumbs = crumbs
            .child(
                icon(&MacIcon::CHEVRON_RIGHT, 8.5)
                    .color(palette.label_tertiary)
                    .a11y_hidden(),
            )
            .child(
                row()
                    .key(format!("archive-crumb-{idx}"))
                    .role("button")
                    .label(*seg)
                    .h(20.0)
                    .px(5.0)
                    .radius(5.0)
                    .center_y()
                    .hover(colors.breadcrumb_hover_bg)
                    .hit()
                    .on_press(move |st: &mut NanoArchiveState| {
                        st.select_tree_dir(nav.clone());
                    })
                    .child(
                        text(*seg)
                            .font(TextStyle::new(11.5, if is_last { 600.0 } else { 460.0 }))
                            .color(if is_last {
                                palette.label_primary
                            } else {
                                palette.label_secondary
                            })
                            .truncate(),
                    ),
            );
    }

    crumbs
}

fn build_selection_summary(
    tab: &ArchiveTabState,
    selected_prefix: &str,
    items_unit: &str,
    theme: &MacTheme,
) -> Option<El> {
    if tab.selected_ids.is_empty() {
        return None;
    }
    let count = tab.selected_ids.len();
    let selected_set: HashSet<&str> = tab.selected_ids.iter().map(String::as_str).collect();
    let total_sel_bytes: u64 = tab
        .entries
        .iter()
        .filter(|e| selected_set.contains(e.id.as_str()))
        .map(|e| e.size_bytes)
        .sum();
    let summary = format!(
        "{selected_prefix} {count} {items_unit} ({})",
        format_bytes(total_sel_bytes)
    );
    Some(
        row()
            .key("archive-selection-summary")
            .px(7.0)
            .h(18.0)
            .radius(9.0)
            .fill(theme.accent_color().alpha(if theme.dark { 0.20 } else { 0.12 }))
            .center()
            .child(
                text(summary)
                    .font(TextStyle::new(11.0, 560.0).tabular_nums())
                    .color(theme.accent_color()),
            ),
    )
}
