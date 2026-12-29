//! Dual-Pane Folder Compare summary bar, diff badge helper, and side-by-side diff list (`OP-P2-02`).

use macos_kit::MacTheme;
use macos_kit::controls::{ButtonRole, MacButton};
use macos_kit::icons::MacIcon;
use macos_kit::tokens::{ControlSize, MacTextStyleExt};
use rune::{Color, El, ScrollSpec, TextStyle, col, el, icon, row, spacer, text};

use shell_ui::UiLocale;
use shell_ui::colors::FilesColors;
use shell_ui::i18n::files::{FilesStrings, files_strings};

/// Maximum number of diff rows materialized in a single compare panel frame to keep node counts
/// bounded even when comparing directories with 10,000+ differences.
pub const COMPARE_MAX_VISIBLE_ROWS: usize = 200;

/// Per-entry classification produced by comparing the left and right panes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FolderDiffKind {
    OnlyLeft,
    OnlyRight,
    NewerLeft,
    NewerRight,
    Different,
    Identical,
}

impl FolderDiffKind {
    /// Returns `true` when the entry differs between left and right panes.
    #[must_use]
    pub const fn is_difference(self) -> bool {
        !matches!(self, Self::Identical)
    }

    /// Localized concise label for this diff badge.
    #[must_use]
    pub const fn label(self, s: &FilesStrings) -> &'static str {
        match self {
            Self::OnlyLeft => s.compare_only_left,
            Self::OnlyRight => s.compare_only_right,
            Self::NewerLeft => s.compare_newer_left,
            Self::NewerRight => s.compare_newer_right,
            Self::Different => s.compare_different,
            Self::Identical => s.compare_identical,
        }
    }

    /// Stable key suffix for UI elements representing this diff kind.
    #[must_use]
    pub const fn key_suffix(self) -> &'static str {
        match self {
            Self::OnlyLeft => "only-left",
            Self::OnlyRight => "only-right",
            Self::NewerLeft => "newer-left",
            Self::NewerRight => "newer-right",
            Self::Different => "different",
            Self::Identical => "identical",
        }
    }
}

/// Single aligned row inside the dual-pane folder comparison table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderCompareRow {
    pub relative_path: String,
    pub is_dir: bool,
    pub kind: FolderDiffKind,
    pub left_size: Option<String>,
    pub left_modified: Option<String>,
    pub right_size: Option<String>,
    pub right_modified: Option<String>,
    pub selected: bool,
}

/// Aggregated diff counters shown in the folder compare summary bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FolderCompareCounts {
    pub only_left: usize,
    pub only_right: usize,
    pub newer_left: usize,
    pub newer_right: usize,
    pub different: usize,
    pub identical: usize,
}

impl FolderCompareCounts {
    /// Computes exact counters from a slice of [`FolderCompareRow`] entries.
    #[must_use]
    pub fn from_rows(rows: &[FolderCompareRow]) -> Self {
        let mut counts = Self::default();
        for item in rows {
            match item.kind {
                FolderDiffKind::OnlyLeft => counts.only_left += 1,
                FolderDiffKind::OnlyRight => counts.only_right += 1,
                FolderDiffKind::NewerLeft => counts.newer_left += 1,
                FolderDiffKind::NewerRight => counts.newer_right += 1,
                FolderDiffKind::Different => counts.different += 1,
                FolderDiffKind::Identical => counts.identical += 1,
            }
        }
        counts
    }

    /// Total number of non-identical rows across all difference categories.
    #[must_use]
    pub const fn total_diffs(self) -> usize {
        self.only_left + self.only_right + self.newer_left + self.newer_right + self.different
    }
}

/// Self-contained view model for [`build_folder_compare_bar`] and [`build_folder_compare_panel`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderCompareView {
    pub active: bool,
    pub left_root: String,
    pub right_root: String,
    pub show_diffs_only: bool,
    pub counts: FolderCompareCounts,
    pub rows: Vec<FolderCompareRow>,
}

/// Semantic user interaction events emitted by the folder compare bar and diff panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolderCompareEvent {
    ToggleShowDiffsOnly,
    SelectAllDifferences,
    SyncLeftToRight,
    SelectRow(String),
    Close,
}

/// Returns the visible slice of comparison rows honoring `compare.show_diffs_only`.
#[must_use]
pub fn filter_compare_rows(compare: &FolderCompareView) -> Vec<&FolderCompareRow> {
    compare
        .rows
        .iter()
        .filter(|row| !compare.show_diffs_only || row.kind.is_difference())
        .collect()
}

/// Builds a compact semantic pill badge representing `kind` across Light, Dark, and Reduce
/// Transparency themes.
#[must_use]
pub fn build_diff_kind_badge(
    kind: FolderDiffKind,
    theme: &MacTheme,
    colors: &FilesColors,
    locale: UiLocale,
) -> El {
    let s = files_strings(locale);
    let (bg, fg) = match kind {
        FolderDiffKind::OnlyLeft => (colors.diff_only_left_bg, colors.diff_only_left_fg),
        FolderDiffKind::OnlyRight => (colors.diff_only_right_bg, colors.diff_only_right_fg),
        FolderDiffKind::NewerLeft | FolderDiffKind::NewerRight => (colors.diff_newer_bg, colors.diff_newer_fg),
        FolderDiffKind::Different => (colors.diff_different_bg, colors.diff_different_fg),
        FolderDiffKind::Identical => (colors.input_well_bg, theme.palette().label_tertiary),
    };

    row()
        .key(format!("nanofiles-diff-badge-{}", kind.key_suffix()))
        .h(18.0)
        .px(7.0)
        .radius(9.0)
        .center()
        .fill(bg)
        .child(text(kind.label(s)).font(TextStyle::new(10.0, 600.0)).color(fg))
}

/// Builds the top Liquid Glass folder compare summary & action bar when `compare.active`.
pub fn build_folder_compare_bar<S, F>(
    compare: &FolderCompareView,
    theme: &MacTheme,
    colors: &FilesColors,
    locale: UiLocale,
    on_event: F,
) -> Option<El>
where
    S: 'static,
    F: Fn(&mut S, FolderCompareEvent) + Clone + 'static,
{
    if !compare.active {
        return None;
    }

    let s = files_strings(locale);
    let palette = theme.palette();
    let counts = compare.counts;
    let has_diffs = counts.total_diffs() > 0;
    let (toggle_cb, select_cb, sync_cb, close_cb) = (
        on_event.clone(),
        on_event.clone(),
        on_event.clone(),
        on_event,
    );

    let counters = row()
        .key("nanofiles-compare-counters")
        .gap(5.0)
        .wrap()
        .center_y()
        .child(build_counter_pill("left", s.compare_only_left, counts.only_left, colors.diff_only_left_bg, colors.diff_only_left_fg))
        .child(build_counter_pill("right", s.compare_only_right, counts.only_right, colors.diff_only_right_bg, colors.diff_only_right_fg))
        .child(build_counter_pill("newer-left", s.compare_newer_left, counts.newer_left, colors.diff_newer_bg, colors.diff_newer_fg))
        .child(build_counter_pill("newer-right", s.compare_newer_right, counts.newer_right, colors.diff_newer_bg, colors.diff_newer_fg))
        .child(build_counter_pill("different", s.compare_different, counts.different, colors.diff_different_bg, colors.diff_different_fg))
        .child(build_counter_pill("identical", s.compare_identical, counts.identical, colors.input_well_bg, palette.label_secondary));

    let diffs_only_btn = build_filter_toggle_pill(
        compare.show_diffs_only,
        s.compare_diffs_only,
        theme,
        colors,
        move |st: &mut S| toggle_cb(st, FolderCompareEvent::ToggleShowDiffsOnly),
    );
    let select_btn = MacButton::new(s.compare_select_diffs)
        .key("nanofiles-compare-select-diffs")
        .size(ControlSize::Small)
        .disabled(!has_diffs)
        .on_press(move |st: &mut S| select_cb(st, FolderCompareEvent::SelectAllDifferences))
        .build(theme);
    let sync_btn = MacButton::new(s.compare_sync_left_to_right)
        .key("nanofiles-compare-sync-ltr")
        .size(ControlSize::Small)
        .role(ButtonRole::Prominent)
        .icon(&MacIcon::ARROW_MOVE_DISK)
        .disabled(!has_diffs)
        .on_press(move |st: &mut S| sync_cb(st, FolderCompareEvent::SyncLeftToRight))
        .build(theme);
    let close_btn = el()
        .key("nanofiles-compare-close")
        .role("button")
        .label(s.compare_close)
        .help(s.compare_close)
        .size(22.0, 22.0)
        .radius(11.0)
        .center()
        .hover(colors.row_hover_bg)
        .hit()
        .no_window_drag()
        .on_press(move |st: &mut S| close_cb(st, FolderCompareEvent::Close))
        .child(icon(&MacIcon::XMARK, 10.5).color(palette.label_secondary).a11y_hidden());

    Some(
        col()
            .key("nanofiles-compare-bar")
            .role("region")
            .label(s.compare_title)
            .w_full()
            .fill(colors.search_bar_bg)
            .child(
                row()
                    .w_full()
                    .px(12.0)
                    .py(7.0)
                    .gap(8.0)
                    .center_y()
                    .child(icon(&MacIcon::SPLIT_PANES, 13.5).color(theme.accent_color()).a11y_hidden())
                    .child(text(s.compare_title).font(TextStyle::new(12.0, 620.0)).color(palette.label_primary))
                    .child(counters)
                    .child(spacer())
                    .child(diffs_only_btn)
                    .child(select_btn)
                    .child(sync_btn)
                    .child(close_btn),
            )
            .child(el().w_full().h(theme.hairline_dip()).fill(colors.hairline).a11y_hidden()),
    )
}

/// Builds the full side-by-side folder comparison panel (summary bar + aligned diff list).
pub fn build_folder_compare_panel<S, F>(
    compare: &FolderCompareView,
    theme: &MacTheme,
    colors: &FilesColors,
    locale: UiLocale,
    on_event: F,
) -> Option<El>
where
    S: 'static,
    F: Fn(&mut S, FolderCompareEvent) + Clone + 'static,
{
    if !compare.active {
        return None;
    }

    let s = files_strings(locale);
    let palette = theme.palette();
    let bar = build_folder_compare_bar(compare, theme, colors, locale, on_event.clone())?;
    let visible = filter_compare_rows(compare);

    let header = row()
        .key("nanofiles-compare-list-header")
        .w_full()
        .h(26.0)
        .px(12.0)
        .gap(10.0)
        .center_y()
        .fill(colors.header_bg)
        .child(text(&compare.left_root).font(TextStyle::new(11.0, 560.0)).color(palette.label_secondary).truncate().grow(1.0).shrink())
        .child(text(s.compare_title).w(92.0).font(TextStyle::new(10.5, 560.0)).color(palette.label_tertiary))
        .child(text(&compare.right_root).font(TextStyle::new(11.0, 560.0)).color(palette.label_secondary).truncate().grow(1.0).shrink());

    let mut list = col().key("nanofiles-compare-rows").w_full().px(8.0).py(6.0).gap(3.0);
    if visible.is_empty() {
        list = list.child(
            row()
                .w_full()
                .py(28.0)
                .center()
                .child(text(s.compare_identical).font(TextStyle::new(12.5, 500.0)).color(palette.label_tertiary)),
        );
    } else {
        let total_visible = visible.len();
        let rendered_count = total_visible.min(COMPARE_MAX_VISIBLE_ROWS);
        for (idx, item) in visible.into_iter().take(rendered_count).enumerate() {
            list = list.child(build_compare_row(idx, item, theme, colors, locale, on_event.clone()));
        }
        if total_visible > rendered_count {
            list = list.child(
                row()
                    .key("nanofiles-compare-truncation-badge")
                    .w_full()
                    .py(10.0)
                    .center()
                    .child(
                        row()
                            .h(22.0)
                            .px(10.0)
                            .radius(11.0)
                            .center()
                            .fill(colors.status_pill_bg)
                            .child(
                                text(format!("{rendered_count} / {total_visible} {}", s.items_unit))
                                    .font(TextStyle::new(11.0, 560.0).tabular_nums())
                                    .color(theme.accent_color()),
                            ),
                    ),
            );
        }
    }

    Some(
        col()
            .key("nanofiles-compare-panel")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .fill(colors.content_bg)
            .child(bar)
            .child(header)
            .child(el().w_full().h(theme.hairline_dip()).fill(colors.hairline).a11y_hidden())
            .child(
                col()
                    .key("nanofiles-compare-scroll")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(ScrollSpec::default())
                    .child(list),
            ),
    )
}

fn build_compare_row<S, F>(
    idx: usize,
    item: &FolderCompareRow,
    theme: &MacTheme,
    colors: &FilesColors,
    locale: UiLocale,
    on_event: F,
) -> El
where
    S: 'static,
    F: Fn(&mut S, FolderCompareEvent) + Clone + 'static,
{
    let rel_owned = item.relative_path.clone();
    let badge = build_diff_kind_badge(item.kind, theme, colors, locale);
    let left_meta = format_side_meta(item.left_size.as_deref(), item.left_modified.as_deref());
    let right_meta = format_side_meta(item.right_size.as_deref(), item.right_modified.as_deref());
    let base_fill = if item.selected {
        colors.row_selected_inactive_bg
    } else if idx % 2 == 1 {
        colors.row_zebra_bg
    } else {
        Color::TRANSPARENT
    };

    row()
        .key(format!("nanofiles-compare-row-{idx}"))
        .role("button")
        .label(item.relative_path.clone())
        .w_full()
        .h(30.0)
        .px(8.0)
        .gap(10.0)
        .radius(7.0)
        .continuous_corners()
        .center_y()
        .fill(base_fill)
        .hover(colors.row_hover_bg)
        .hit()
        .no_window_drag()
        .on_press(move |st: &mut S| on_event(st, FolderCompareEvent::SelectRow(rel_owned.clone())))
        .child(build_side_cell(item.kind != FolderDiffKind::OnlyRight, item.is_dir, &item.relative_path, &left_meta, theme, colors))
        .child(row().w(92.0).center().child(badge))
        .child(build_side_cell(item.kind != FolderDiffKind::OnlyLeft, item.is_dir, &item.relative_path, &right_meta, theme, colors))
}

fn build_side_cell(
    present: bool,
    is_dir: bool,
    name: &str,
    meta: &str,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let palette = theme.palette();
    if !present {
        return row()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .child(text("—").font(TextStyle::new(11.5, 450.0)).color(palette.label_tertiary));
    }

    let glyph = if is_dir { &MacIcon::FOLDER } else { &MacIcon::DOC };
    let glyph_color = if is_dir { colors.icon_folder } else { colors.icon_document };

    let mut cell = row()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(6.0)
        .center_y()
        .child(icon(glyph, 13.0).color(glyph_color).a11y_hidden())
        .child(text(name).font(TextStyle::new(12.0, 480.0)).color(palette.label_primary).truncate().grow(1.0).shrink());
    if !meta.is_empty() {
        cell = cell.child(text(meta).font(TextStyle::new(10.5, 440.0).tabular_nums()).color(palette.label_tertiary).truncate());
    }
    cell
}

fn format_side_meta(size: Option<&str>, modified: Option<&str>) -> String {
    match (size.filter(|s| !s.is_empty()), modified.filter(|m| !m.is_empty())) {
        (Some(sz), Some(md)) => format!("{sz} · {md}"),
        (Some(sz), None) => sz.to_owned(),
        (None, Some(md)) => md.to_owned(),
        (None, None) => String::new(),
    }
}

fn build_counter_pill(key_suffix: &'static str, label: &str, count: usize, bg: Color, fg: Color) -> El {
    row()
        .key(format!("nanofiles-compare-cnt-{key_suffix}"))
        .h(20.0)
        .px(7.0)
        .gap(4.0)
        .radius(10.0)
        .center_y()
        .fill(bg)
        .child(text(label).font(TextStyle::new(10.5, 540.0)).color(fg))
        .child(text(count.to_string()).font(TextStyle::new(10.5, 650.0).tabular_nums()).color(fg))
}

fn build_filter_toggle_pill<S>(
    active: bool,
    label: &'static str,
    theme: &MacTheme,
    colors: &FilesColors,
    on_press: impl Fn(&mut S) + 'static,
) -> El
where
    S: 'static,
{
    let fg = if active { colors.search_option_active_fg } else { theme.palette().label_secondary };
    row()
        .key("nanofiles-compare-diffs-only")
        .role("button")
        .label(label)
        .help(label)
        .h(22.0)
        .px(8.0)
        .gap(4.0)
        .radius(6.0)
        .continuous_corners()
        .center()
        .fill(if active { colors.search_option_active_bg } else { colors.search_option_bg })
        .border(theme.hairline_dip(), if active { colors.search_option_active_border } else { colors.search_chip_border })
        .hover(if active { colors.search_option_active_bg } else { colors.search_option_hover_bg })
        .hit()
        .no_window_drag()
        .on_press(on_press)
        .child(icon(&MacIcon::FILTER_FUNNEL, 10.5).color(fg).a11y_hidden())
        .child(text(label).font(TextStyle::new(11.0, if active { 600.0 } else { 480.0 })).color(fg))
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_ui::colors::files_colors;

    fn sample_compare_view(show_diffs_only: bool) -> FolderCompareView {
        let rows = vec![
            FolderCompareRow {
                relative_path: "README.md".to_owned(),
                is_dir: false,
                kind: FolderDiffKind::Identical,
                left_size: Some("4.2 KB".to_owned()),
                left_modified: Some("2026-03-10".to_owned()),
                right_size: Some("4.2 KB".to_owned()),
                right_modified: Some("2026-03-10".to_owned()),
                selected: false,
            },
            FolderCompareRow {
                relative_path: "src/main.rs".to_owned(),
                is_dir: false,
                kind: FolderDiffKind::NewerLeft,
                left_size: Some("18.1 KB".to_owned()),
                left_modified: Some("2026-03-15".to_owned()),
                right_size: Some("17.4 KB".to_owned()),
                right_modified: Some("2026-03-12".to_owned()),
                selected: true,
            },
            FolderCompareRow {
                relative_path: "docs/design.md".to_owned(),
                is_dir: false,
                kind: FolderDiffKind::OnlyLeft,
                left_size: Some("9.0 KB".to_owned()),
                left_modified: None,
                right_size: None,
                right_modified: None,
                selected: false,
            },
            FolderCompareRow {
                relative_path: "assets".to_owned(),
                is_dir: true,
                kind: FolderDiffKind::OnlyRight,
                left_size: None,
                left_modified: None,
                right_size: None,
                right_modified: None,
                selected: false,
            },
        ];
        let counts = FolderCompareCounts::from_rows(&rows);
        FolderCompareView {
            active: true,
            left_root: "C:\\Work\\NanoDock".to_owned(),
            right_root: "D:\\Backup\\NanoDock".to_owned(),
            show_diffs_only,
            counts,
            rows,
        }
    }

    #[test]
    fn counts_and_diff_filter_match_rows() {
        let view = sample_compare_view(true);
        assert_eq!(view.counts.only_left, 1);
        assert_eq!(view.counts.only_right, 1);
        assert_eq!(view.counts.newer_left, 1);
        assert_eq!(view.counts.identical, 1);
        assert_eq!(view.counts.total_diffs(), 3);
        assert_eq!(filter_compare_rows(&view).len(), 3);
        assert_eq!(filter_compare_rows(&sample_compare_view(false)).len(), 4);
    }

    #[test]
    fn compare_bar_and_panel_build_across_all_theme_variants() {
        let inactive = FolderCompareView::default();
        let light = MacTheme::default();
        let light_colors = files_colors(false, false);
        assert!(build_folder_compare_bar(&inactive, &light, &light_colors, UiLocale::EnUs, |_: &mut (), _| {}).is_none());

        let view = sample_compare_view(true);
        for (dark, rt) in [(false, false), (true, false), (false, true), (true, true)] {
            let th = MacTheme { dark, reduce_transparency: rt, ..Default::default() };
            let cols = files_colors(dark, rt);
            assert!(build_folder_compare_bar(&view, &th, &cols, UiLocale::ZhCn, |_: &mut (), _| {}).is_some());
            assert!(build_folder_compare_panel(&view, &th, &cols, UiLocale::ZhTw, |_: &mut (), _| {}).is_some());
        }
    }

    #[test]
    fn compare_panel_caps_rendered_rows_and_splits_newer_counters() {
        let rows: Vec<FolderCompareRow> = (0..(COMPARE_MAX_VISIBLE_ROWS + 50))
            .map(|idx| FolderCompareRow {
                relative_path: format!("file_{idx}.txt"),
                is_dir: false,
                kind: if idx % 2 == 0 { FolderDiffKind::NewerLeft } else { FolderDiffKind::NewerRight },
                left_size: Some("1 KB".to_owned()),
                left_modified: None,
                right_size: Some("1 KB".to_owned()),
                right_modified: None,
                selected: false,
            })
            .collect();
        let counts = FolderCompareCounts::from_rows(&rows);
        assert_eq!(counts.newer_left, 125);
        assert_eq!(counts.newer_right, 125);
        let view = FolderCompareView {
            active: true,
            left_root: "C:\\A".to_owned(),
            right_root: "D:\\B".to_owned(),
            show_diffs_only: true,
            counts,
            rows,
        };
        let th = MacTheme::default();
        let cols = files_colors(false, false);
        assert!(build_folder_compare_panel(&view, &th, &cols, UiLocale::EnUs, |_: &mut (), _| {}).is_some());
    }
}
