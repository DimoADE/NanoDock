//! Virtualized Explorer entry table: 28pt sticky sortable header, r=8pt accent selected capsule,
//! lock icon, 28×4pt compression ratio micro-bar, temp-edit banner, and drag-over drop prompt.

use std::collections::HashSet;
use std::sync::atomic::Ordering;

use macos_kit::controls::{ButtonRole, MacButton};
use macos_kit::icons::MacIcon;
use macos_kit::tokens::MacAccent;
use macos_kit::{MacTextStyleExt, MacTheme, VirtualViewportSpec, compute_virtual_slice};
use rune::{Color, El, Icon, ScrollPos, ScrollSpec, TextStyle, Tx, col, el, icon, row, spacer, text};
use shell_ui::colors::FilesColors;
use shell_ui::i18n::archive::{ArchiveStrings, archive_strings};

use super::model::{
    ARCHIVE_LIST_HEADER_HEIGHT_DIP, ArchiveAction, ArchiveEntryKind, ArchiveEntryRow,
    ArchiveSortDir, ArchiveSortField, ArchiveTabState, TempEditBannerState, format_bytes,
};
use super::state::NanoArchiveState;

const ROW_HEIGHT_DIP: f32 = 28.0;
const ROW_RADIUS_DIP: f32 = 8.0;
const ROW_INSET_X_DIP: f32 = 10.0;
const COL_SIZE_W_DIP: f32 = 90.0;
const COL_PACKED_W_DIP: f32 = 90.0;
const COL_RATIO_W_DIP: f32 = 96.0;
const COL_MODIFIED_W_DIP: f32 = 128.0;
const RATIO_BAR_W_DIP: f32 = 28.0;
const RATIO_BAR_H_DIP: f32 = 4.0;

/// Builds the complete Explorer table region (banners + sticky header + virtualized list + drop overlay).
pub fn build_entry_table(
    state: &NanoArchiveState,
    tab: &ArchiveTabState,
    viewport_h: f32,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let s = archive_strings(state.locale);
    let rows = state.filtered_entries();
    let body_h = (viewport_h - ARCHIVE_LIST_HEADER_HEIGHT_DIP).max(120.0);
    let scroll_body = if rows.is_empty() {
        build_empty_placeholder(s, theme)
    } else {
        build_virtual_list(state, tab, &rows, body_h, theme, colors)
    };

    let mut table_col = col().key("archive-entry-table").w_full().grow(1.0).min_h(0.0).fill(colors.content_bg);
    if let Some(banner) = &state.temp_edit_banner
        && banner.archive_path.eq_ignore_ascii_case(&tab.archive_path)
    {
        table_col = table_col.child(build_temp_edit_banner(banner, s, theme, colors));
    }
    if let Some(missing) = &tab.missing_volume {
        table_col = table_col.child(build_missing_volume_banner(missing, theme, colors));
    }
    table_col = table_col
        .child(build_sticky_header(tab, s, theme, colors))
        .child(el().w_full().h(theme.hairline_dip()).fill(colors.hairline).a11y_hidden())
        .child(scroll_body);

    let mut container = el()
        .key("archive-entry-table-host").w_full().grow(1.0).min_h(0.0)
        .on_drop_hover(|st: &mut NanoArchiveState, hovered, _| st.drag_over_active = hovered)
        .on_drop_files(|st: &mut NanoArchiveState, paths, _| {
            st.drag_over_active = false;
            let list: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
            if !list.is_empty() { st.emit(ArchiveAction::DropPaths(list)); }
        })
        .child(table_col);

    if state.drag_over_active {
        container = container.child(build_drag_over_overlay(tab, s, theme, colors));
    }
    container
}

fn build_temp_edit_banner(banner: &TempEditBannerState, s: &ArchiveStrings, theme: &MacTheme, colors: &FilesColors) -> El {
    let (ap, ep, tp, ig) = (
        banner.archive_path.clone(),
        banner.entry_path.clone(),
        banner.temp_path.clone(),
        banner.temp_path.clone(),
    );
    let target_label = if banner.archive_name.is_empty() {
        banner.file_name.clone()
    } else {
        format!("{} ({})", banner.file_name, banner.archive_name)
    };
    row()
        .key("archive-temp-edit-banner").w_full().px(12.0).py(7.0).gap(8.0).center_y()
        .fill(theme.accent_color().alpha(if theme.dark { 0.18 } else { 0.10 }))
        .border_sides([0.0, 0.0, theme.hairline_dip(), 0.0], colors.hairline)
        .child(icon(&MacIcon::INFO_CIRCLE, 14.0).color(theme.accent_color()).a11y_hidden())
        .child(
            text(format!("{} · {target_label}", s.temp_edit_banner))
                .font(TextStyle::new(12.0, 540.0)).color(theme.palette().label_primary).truncate().grow(1.0).shrink(),
        )
        .child(
            MacButton::new(s.update_to_archive).key("archive-temp-edit-update").role(ButtonRole::Prominent)
                .on_press(move |st: &mut NanoArchiveState| {
                    st.temp_edit_banner = None;
                    st.emit(ArchiveAction::TempEditUpdate {
                        archive_path: ap.clone(),
                        entry_path: ep.clone(),
                        temp_path: tp.clone(),
                    });
                }).build(theme),
        )
        .child(
            MacButton::new(s.ignore).key("archive-temp-edit-ignore")
                .on_press(move |st: &mut NanoArchiveState| {
                    st.temp_edit_banner = None;
                    st.emit(ArchiveAction::TempEditIgnore(ig.clone()));
                }).build(theme),
        )
}

fn build_missing_volume_banner(missing: &str, theme: &MacTheme, colors: &FilesColors) -> El {
    let warn = MacAccent::Orange.color(theme.dark, theme.high_contrast);
    row()
        .key("archive-missing-vol-banner").w_full().px(12.0).py(6.0).gap(8.0).center_y()
        .fill(warn.alpha(if theme.dark { 0.20 } else { 0.12 }))
        .border_sides([0.0, 0.0, theme.hairline_dip(), 0.0], colors.hairline)
        .child(icon(&MacIcon::EXCLAMATION_TRIANGLE, 14.0).color(warn).a11y_hidden())
        .child(text(missing).font(TextStyle::new(12.0, 540.0)).color(theme.palette().label_primary).truncate())
}

fn build_sticky_header(tab: &ArchiveTabState, s: &ArchiveStrings, theme: &MacTheme, colors: &FilesColors) -> El {
    let sep = || el().size(theme.hairline_dip(), 14.0).fill(colors.column_divider).a11y_hidden();
    row()
        .key("archive-table-header").w_full().h(ARCHIVE_LIST_HEADER_HEIGHT_DIP).px(ROW_INSET_X_DIP).center_y()
        .fill(colors.header_bg)
        .child(header_cell("name", s.col_name, ArchiveSortField::Name, None, false, tab, theme, colors))
        .child(sep())
        .child(header_cell("size", s.col_size, ArchiveSortField::Size, Some(COL_SIZE_W_DIP), true, tab, theme, colors))
        .child(sep())
        .child(header_cell("packed", s.col_packed, ArchiveSortField::Packed, Some(COL_PACKED_W_DIP), true, tab, theme, colors))
        .child(sep())
        .child(header_cell("ratio", s.col_ratio, ArchiveSortField::Ratio, Some(COL_RATIO_W_DIP), false, tab, theme, colors))
        .child(sep())
        .child(header_cell("modified", s.col_modified, ArchiveSortField::Modified, Some(COL_MODIFIED_W_DIP), false, tab, theme, colors))
}

#[allow(clippy::too_many_arguments)]
fn header_cell(
    slug: &'static str, label: &'static str, field: ArchiveSortField, fixed_w: Option<f32>,
    right_align: bool, tab: &ArchiveTabState, theme: &MacTheme, colors: &FilesColors,
) -> El {
    let p = theme.palette();
    let active = tab.sort_field == field;
    let mut cell = row()
        .key(format!("archive-col-hdr-{slug}")).role("button").label(label)
        .h(ARCHIVE_LIST_HEADER_HEIGHT_DIP).px(8.0).gap(4.0).center_y()
        .hover(colors.row_hover_bg).hit()
        .on_press(move |st: &mut NanoArchiveState| st.toggle_sort(field));
    cell = match fixed_w {
        Some(w) => cell.w(w),
        None => cell.grow(1.0).shrink().min_w(160.0),
    };
    let lbl = text(label)
        .font(TextStyle::new(11.5, if active { 620.0 } else { 510.0 }))
        .color(if active { p.label_primary } else { p.label_secondary }).truncate();
    cell = if right_align { cell.child(spacer()).child(lbl) } else { cell.child(lbl).child(spacer()) };
    if active {
        let g = if tab.sort_dir == ArchiveSortDir::Asc { &MacIcon::LIST_SORT_ASC } else { &MacIcon::LIST_SORT_DESC };
        cell = cell.child(icon(g, 10.5).color(p.label_secondary).a11y_hidden());
    }
    cell
}

fn build_virtual_list(
    state: &NanoArchiveState, tab: &ArchiveTabState, rows: &[&ArchiveEntryRow],
    body_h: f32, theme: &MacTheme, colors: &FilesColors,
) -> El {
    const ARCHIVE_PRELOAD_OVERSCAN_ROWS: usize = 36;
    let total_rows = rows.len();
    let slice = compute_virtual_slice(
        VirtualViewportSpec::new(total_rows, ROW_HEIGHT_DIP, tab.scroll_offset, body_h)
            .with_overscan(ARCHIVE_PRELOAD_OVERSCAN_ROWS),
    );
    let selected_set: HashSet<&str> = tab.selected_ids.iter().map(String::as_str).collect();
    let mut list = col().key("archive-virtual-rows").role("list").w_full().py(4.0);
    if slice.top_spacer_height > 0.0 {
        list = list.child(el().key("archive-vtop").w_full().h(slice.top_spacer_height).a11y_hidden());
    }
    for idx in slice.range() {
        let entry = rows[idx];
        let selected = selected_set.contains(entry.id.as_str());
        list = list.child(build_entry_row(state, selected, entry, idx, theme, colors));
    }
    if slice.bottom_spacer_height > 0.0 {
        list = list.child(el().key("archive-vbot").w_full().h(slice.bottom_spacer_height).a11y_hidden());
    }
    let rendered_win = (slice.start, slice.end);
    let scroll_bits = state.live_scroll_y_bits.clone();
    col()
        .key("archive-table-scroll").w_full().grow(1.0).min_h(0.0)
        .scroll(ScrollSpec::default())
        .on_scroll_offset(move |pos: ScrollPos| {
            scroll_bits.store(pos.offset[1].max(0.0).to_bits(), Ordering::Relaxed);
        })
        .child(list.on_layout_tx(move |st: &mut NanoArchiveState, _rect, tx: &mut Tx| {
            let live_y = f32::from_bits(st.live_scroll_y_bits.load(Ordering::Relaxed)).max(0.0);
            let next_slice = compute_virtual_slice(
                VirtualViewportSpec::new(total_rows, ROW_HEIGHT_DIP, live_y, body_h)
                    .with_overscan(ARCHIVE_PRELOAD_OVERSCAN_ROWS),
            );
            let window_changed = (next_slice.start, next_slice.end) != rendered_win;
            if let Some(tab_mut) = st.active_tab_mut() {
                tab_mut.scroll_offset = live_y;
            }
            if !window_changed {
                tx.live_only();
            }
        }))
}

fn build_entry_row(
    state: &NanoArchiveState, selected: bool, entry: &ArchiveEntryRow,
    idx: usize, theme: &MacTheme, colors: &FilesColors,
) -> El {
    let p = theme.palette();
    let active_sel = selected && state.window_active;
    let bg = if active_sel { colors.row_selected_bg }
        else if selected { colors.row_selected_inactive_bg }
        else if idx % 2 == 1 { colors.row_zebra_bg }
        else { Color::TRANSPARENT };
    let primary_fg = if active_sel { Color::WHITE } else { p.label_primary };
    let secondary_fg = if active_sel { Color::WHITE.alpha(0.86) } else { p.label_secondary };
    let (glyph, tint) = entry_icon_and_tint(entry.kind, active_sel, colors);
    let (open_path, is_dir) = (entry.full_path.clone(), entry.is_dir);

    let mut name_cell = row().grow(1.0).shrink().min_w(160.0).px(8.0).gap(6.0).center_y();
    if entry.encrypted {
        let lock_c = if active_sel { Color::WHITE.alpha(0.92) } else { MacAccent::Orange.color(theme.dark, theme.high_contrast) };
        name_cell = name_cell.child(icon(&MacIcon::LOCK, 11.5).color(lock_c).a11y_hidden());
    }
    name_cell = name_cell
        .child(icon(glyph, 14.5).color(tint).a11y_hidden())
        .child(text(&entry.name).font(TextStyle::new(12.5, if is_dir { 540.0 } else { 440.0 })).color(primary_fg).truncate().grow(1.0).shrink());

    let size_txt = if is_dir { "--".to_owned() } else { format_bytes(entry.size_bytes) };
    let packed_txt = if is_dir { "--".to_owned() } else { format_bytes(entry.packed_bytes) };

    let pill = row()
        .key(format!("archive-row-{idx}")).role("listitem").label(&entry.name)
        .w_full().h(ROW_HEIGHT_DIP).radius(ROW_RADIUS_DIP).continuous_corners().center_y()
        .fill(bg).hover(if selected { bg } else { colors.row_hover_bg }).hit()
        .on_press(move |st: &mut NanoArchiveState, tx: &mut Tx| {
            st.dismiss_popups();
            let mods = tx.mods();
            st.select_visible_row(idx, mods.ctrl || mods.cmd, mods.shift);
        })
        .on_double_press(move |st: &mut NanoArchiveState| {
            st.dismiss_popups();
            if is_dir { st.select_tree_dir(open_path.clone()); }
            else { st.emit(ArchiveAction::OpenEntry(open_path.clone())); }
        })
        .child(name_cell)
        .child(tabular_cell(COL_SIZE_W_DIP, &size_txt, secondary_fg, true))
        .child(tabular_cell(COL_PACKED_W_DIP, &packed_txt, secondary_fg, true))
        .child(build_ratio_cell(entry, active_sel, secondary_fg, theme))
        .child(tabular_cell(COL_MODIFIED_W_DIP, &entry.modified_label, secondary_fg, false));

    row().key(format!("archive-row-wrap-{idx}")).w_full().px(ROW_INSET_X_DIP).child(pill)
}

fn tabular_cell(width: f32, value: &str, fg: Color, right_align: bool) -> El {
    let lbl = text(value).font(TextStyle::new(12.0, 440.0).tabular_nums()).color(fg).truncate();
    let cell = row().w(width).px(8.0).center_y();
    if right_align { cell.child(spacer()).child(lbl) } else { cell.child(lbl) }
}

fn build_ratio_cell(entry: &ArchiveEntryRow, active_sel: bool, fg: Color, theme: &MacTheme) -> El {
    if entry.is_dir {
        return tabular_cell(COL_RATIO_W_DIP, "--", fg, false);
    }
    let pct = entry.compression_ratio_pct();
    let fill_w = (RATIO_BAR_W_DIP * (pct / 100.0)).clamp(2.0, RATIO_BAR_W_DIP);
    let bar_fill = if active_sel { Color::WHITE.alpha(0.92) }
        else if pct >= 60.0 { MacAccent::Green.color(theme.dark, theme.high_contrast) }
        else if pct >= 25.0 { theme.accent_color() }
        else { theme.palette().label_tertiary };
    let track_fill = if active_sel { Color::WHITE.alpha(0.28) } else { theme.palette().fill_secondary };

    row().w(COL_RATIO_W_DIP).px(8.0).gap(6.0).center_y()
        .child(
            el().size(RATIO_BAR_W_DIP, RATIO_BAR_H_DIP).radius(2.0).clip_rounded(2.0).fill(track_fill)
                .child(el().size(fill_w, RATIO_BAR_H_DIP).radius(2.0).fill(bar_fill)).a11y_hidden(),
        )
        .child(text(format!("{pct:.0}%")).font(TextStyle::new(11.5, 480.0).tabular_nums()).color(fg))
}

fn entry_icon_and_tint(kind: ArchiveEntryKind, selected_on_accent: bool, colors: &FilesColors) -> (&'static Icon, Color) {
    let glyph = match kind {
        ArchiveEntryKind::Folder => &MacIcon::FOLDER,
        ArchiveEntryKind::Archive => &MacIcon::ARCHIVE_BOX,
        ArchiveEntryKind::Code => &MacIcon::TERMINAL,
        ArchiveEntryKind::Image => &MacIcon::PHOTO,
        ArchiveEntryKind::Audio => &MacIcon::MUSIC_NOTE,
        ArchiveEntryKind::Video => &MacIcon::FILM,
        ArchiveEntryKind::Executable => &MacIcon::APP_GRID,
        ArchiveEntryKind::Document | ArchiveEntryKind::Other => &MacIcon::DOC,
    };
    if selected_on_accent {
        return (glyph, Color::WHITE);
    }
    let tint = match kind {
        ArchiveEntryKind::Folder => colors.icon_folder,
        ArchiveEntryKind::Archive => colors.icon_archive,
        ArchiveEntryKind::Code => colors.icon_code,
        ArchiveEntryKind::Image => colors.icon_image,
        ArchiveEntryKind::Audio => colors.icon_audio,
        ArchiveEntryKind::Video => colors.icon_video,
        ArchiveEntryKind::Executable => colors.icon_executable,
        ArchiveEntryKind::Document | ArchiveEntryKind::Other => colors.icon_document,
    };
    (glyph, tint)
}

fn build_empty_placeholder(s: &ArchiveStrings, theme: &MacTheme) -> El {
    let p = theme.palette();
    col().key("archive-empty-table").w_full().grow(1.0).center().gap(8.0)
        .child(icon(&MacIcon::ARCHIVE_BOX, 28.0).color(p.label_quaternary).a11y_hidden())
        .child(text(s.drop_prompt_title).font(TextStyle::new(13.0, 500.0)).color(p.label_tertiary))
}

fn build_drag_over_overlay(tab: &ArchiveTabState, s: &ArchiveStrings, theme: &MacTheme, colors: &FilesColors) -> El {
    let target = if tab.current_dir.is_empty() { tab.title.as_str() } else { tab.current_dir.as_str() };
    col()
        .key("archive-drag-over-overlay").absolute(0.0, 0.0).w_full().h_full().px(16.0).py(16.0)
        .fill(colors.shelf_drag_bg).center()
        .child(
            col().px(24.0).py(18.0).gap(8.0).radius(14.0).continuous_corners()
                .fill(theme.surface_fill()).border(1.5, theme.accent_color()).center()
                .child(icon(&MacIcon::ARCHIVE_COMPRESS, 24.0).color(theme.accent_color()).a11y_hidden())
                .child(text(format!("{} → {target}/", s.add_files)).font(TextStyle::new(13.5, 600.0)).color(theme.palette().label_primary)),
        )
}
