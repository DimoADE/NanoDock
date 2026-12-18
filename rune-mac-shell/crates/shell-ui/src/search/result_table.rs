//! Virtualized NanoSearch result table: 28pt sticky sortable column header, thin scanning
//! indicator, O(1) visible-window virtual slicing, `r = 8pt` zebra & accent capsules, and
//! UTF-8-safe multi-span match highlighting for both filename and path columns.

use macos_kit::icons::MacIcon;
use macos_kit::{MacTheme, VirtualViewportSpec, compute_virtual_slice};
use macos_optical::{MacosOpticalElExt, SquircleIconSpec};
use rune::{
    Color, El, Icon, PointerPress, ScrollPos, ScrollSpec, TextStyle, Tx, col, el, icon, row,
    spacer, text,
};

use crate::colors::SearchColors;

use super::model::{
    NANOSEARCH_TABLE_HEADER_HEIGHT_DIP, NanoSearchCallbacks, NanoSearchRowItem,
    NanoSearchSortColumn, NanoSearchSpan,
};
use super::state::{NanoSearchState, format_file_size, split_highlight_segments};
use super::strings::{SearchStrings, search_strings};
use super::view::SEARCH_ROOT_KEY;

const ROW_HEIGHT_COMPACT_DIP: f32 = 26.0;
const ROW_HEIGHT_REGULAR_DIP: f32 = 30.0;
const ROW_RADIUS_DIP: f32 = 8.0;
const ROW_INSET_X_DIP: f32 = 10.0;

/// Key of the virtualized result table scroll container.
pub const RESULT_SCROLL_KEY: &str = "nanosearch-result-scroll";

/// Returns the row height in DIPs for the active density setting.
#[inline]
pub const fn search_row_height_dip(compact: bool) -> f32 {
    if compact {
        ROW_HEIGHT_COMPACT_DIP
    } else {
        ROW_HEIGHT_REGULAR_DIP
    }
}

/// Maps a result row onto its semantic `MacIcon` glyph and color tint.
pub(crate) fn row_glyph_and_tint(
    item: &NanoSearchRowItem,
    colors: &SearchColors,
    on_accent: bool,
) -> (&'static Icon, Color) {
    let ext = item.extension.to_ascii_lowercase();
    let (glyph, tint) = if item.is_dir {
        (&MacIcon::FOLDER, colors.icon_folder)
    } else {
        match ext.as_str() {
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "ico" | "avif" | "heic" => {
                (&MacIcon::PHOTO, colors.icon_image)
            }
            "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" | "flv" => {
                (&MacIcon::FILM, colors.icon_video)
            }
            "mp3" | "wav" | "flac" | "aac" | "ogg" | "m4a" => {
                (&MacIcon::MUSIC_NOTE, colors.icon_audio)
            }
            "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "zst" | "bz2" => {
                (&MacIcon::ARCHIVE_BOX, colors.icon_archive)
            }
            "exe" | "msi" | "appx" | "msix" | "lnk" | "bat" | "cmd" => {
                (&MacIcon::APP_GRID, colors.icon_app)
            }
            "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "go" | "c" | "cpp" | "h" | "hpp"
            | "java" | "cs" | "toml" | "json" | "yaml" | "yml" | "xml" | "html" | "css"
            | "sql" | "sh" | "ps1" | "wgsl" => (&MacIcon::TERMINAL, colors.icon_code),
            _ => (&MacIcon::DOC, colors.icon_document),
        }
    };
    if on_accent {
        (glyph, Color::WHITE)
    } else {
        (glyph, tint)
    }
}

/// Builds a `size × size` icon slot using pre-mipmapped GPU icon pixels when hydrated, falling
/// back to a crisp tinted SF-style `MacIcon`.
pub(crate) fn build_item_icon(
    item: &NanoSearchRowItem,
    size: f32,
    on_accent: bool,
    colors: &SearchColors,
) -> El {
    if let Some(handle) = &item.icon
        && handle.generation() > 0
    {
        return el()
            .size(size, size)
            .squircle_icon(SquircleIconSpec::new(handle.clone()).with_squircle_mask(false))
            .a11y_hidden();
    }
    let (glyph, tint) = row_glyph_and_tint(item, colors, on_accent);
    let glyph_sz = (size * 0.88).clamp(13.0, 44.0);
    el().size(size, size)
        .center()
        .a11y_hidden()
        .child(icon(glyph, glyph_sz).color(tint).a11y_hidden())
}

/// Builds the sticky sortable column header, optional scanning bar, and virtualized result list.
pub(crate) fn build_result_table(
    state: &NanoSearchState,
    callbacks: &NanoSearchCallbacks,
    viewport_h: f32,
    theme: &MacTheme,
    colors: &SearchColors,
) -> El {
    let s = search_strings(state.locale);
    let header = build_sticky_header(state, callbacks, &s, theme, colors);
    let body_h = (viewport_h - NANOSEARCH_TABLE_HEADER_HEIGHT_DIP).max(1.0);

    let body = if state.rows.is_empty() {
        build_empty_state(state, &s, theme)
    } else {
        build_virtual_rows(state, callbacks, body_h, theme, colors)
    };

    let mut table = col()
        .key("nanosearch-result-table")
        .grow(1.0)
        .shrink()
        .min_w(240.0)
        .h_full()
        .min_h(0.0)
        .fill(colors.content_bg)
        .child(header);

    if state.is_scanning {
        table = table.child(
            row()
                .key("nanosearch-scanning-bar")
                .w_full()
                .h(2.0)
                .fill(colors.loading_bar_track)
                .a11y_hidden()
                .child(el().w(220.0).h(2.0).fill(colors.loading_bar_fill)),
        );
    } else {
        table = table.child(
            el().w_full()
                .h(theme.hairline_dip())
                .fill(colors.hairline)
                .a11y_hidden(),
        );
    }

    table.child(body)
}

fn build_sticky_header(
    state: &NanoSearchState,
    callbacks: &NanoSearchCallbacks,
    s: &SearchStrings,
    theme: &MacTheme,
    colors: &SearchColors,
) -> El {
    let size_w = state.column_widths[2].clamp(72.0, 140.0);
    let mod_w = state.column_widths[3].clamp(108.0, 190.0);
    let divider = || {
        el().size(theme.hairline_dip(), 14.0)
            .fill(colors.column_divider)
            .a11y_hidden()
    };

    row()
        .key("nanosearch-table-header")
        .w_full()
        .h(NANOSEARCH_TABLE_HEADER_HEIGHT_DIP)
        .px(ROW_INSET_X_DIP)
        .center_y()
        .fill(colors.header_bg)
        .child(build_header_cell(
            "name",
            s.col_name,
            NanoSearchSortColumn::Name,
            None,
            1.15,
            false,
            state,
            callbacks,
            theme,
            colors,
        ))
        .child(divider())
        .child(build_header_cell(
            "path",
            s.col_path,
            NanoSearchSortColumn::Path,
            None,
            1.0,
            false,
            state,
            callbacks,
            theme,
            colors,
        ))
        .child(divider())
        .child(build_header_cell(
            "size",
            s.col_size,
            NanoSearchSortColumn::Size,
            Some(size_w),
            0.0,
            true,
            state,
            callbacks,
            theme,
            colors,
        ))
        .child(divider())
        .child(build_header_cell(
            "modified",
            s.col_modified,
            NanoSearchSortColumn::Modified,
            Some(mod_w),
            0.0,
            false,
            state,
            callbacks,
            theme,
            colors,
        ))
}

#[allow(clippy::too_many_arguments)]
fn build_header_cell(
    slug: &'static str,
    label: &'static str,
    column: NanoSearchSortColumn,
    fixed_w: Option<f32>,
    flex_grow: f32,
    right_align: bool,
    state: &NanoSearchState,
    callbacks: &NanoSearchCallbacks,
    theme: &MacTheme,
    colors: &SearchColors,
) -> El {
    let palette = theme.palette();
    let active = state.sort_by == column;
    let on_sort = callbacks.on_sort_change.clone();

    let mut cell = row()
        .key(format!("nanosearch-col-hdr-{slug}"))
        .role("button")
        .label(label)
        .h(NANOSEARCH_TABLE_HEADER_HEIGHT_DIP)
        .px(10.0)
        .gap(4.0)
        .center_y()
        .hover(colors.header_hover_bg)
        .hit()
        .no_window_drag()
        .on_press(move |st: &mut NanoSearchState| {
            st.dismiss_popups();
            st.toggle_sort(column);
            if let Some(cb) = &on_sort {
                cb(st.sort_by, st.sort_asc);
            }
        });

    cell = if let Some(w) = fixed_w {
        cell.w(w)
    } else {
        cell.grow(flex_grow).shrink().min_w(120.0)
    };

    let label_el = text(label)
        .font(TextStyle::new(11.5, if active { 620.0 } else { 510.0 }))
        .color(if active {
            palette.label_primary
        } else {
            palette.label_secondary
        })
        .truncate();

    if right_align {
        cell = cell.child(spacer()).child(label_el);
    } else {
        cell = cell.child(label_el).child(spacer());
    }

    if active {
        let glyph = if state.sort_asc {
            &MacIcon::LIST_SORT_ASC
        } else {
            &MacIcon::LIST_SORT_DESC
        };
        cell = cell.child(
            icon(glyph, 10.5)
                .color(theme.accent_color())
                .a11y_hidden(),
        );
    }
    cell
}

fn build_virtual_rows(
    state: &NanoSearchState,
    callbacks: &NanoSearchCallbacks,
    body_h: f32,
    theme: &MacTheme,
    colors: &SearchColors,
) -> El {
    let row_h = search_row_height_dip(state.compact_rows);
    let slice = compute_virtual_slice(VirtualViewportSpec::new(
        state.rows.len(),
        row_h,
        state.scroll_offset,
        body_h,
    ));

    let mut list = col()
        .key("nanosearch-virtual-list")
        .role("list")
        .w_full()
        .py(4.0);

    if slice.top_spacer_height > 0.0 {
        list = list.child(
            el().key("nanosearch-vtop")
                .w_full()
                .h(slice.top_spacer_height)
                .a11y_hidden(),
        );
    }

    for idx in slice.range() {
        let item = &state.rows[idx];
        list = list.child(build_result_row(
            state, callbacks, item, idx, row_h, theme, colors,
        ));
    }

    if slice.bottom_spacer_height > 0.0 {
        list = list.child(
            el().key("nanosearch-vbot")
                .w_full()
                .h(slice.bottom_spacer_height)
                .a11y_hidden(),
        );
    }

    let total_rows = state.rows.len();
    let on_hydrate = callbacks.on_request_viewport_hydrate.clone();
    let last_hydrated = std::sync::Arc::new((
        std::sync::atomic::AtomicUsize::new(slice.start_index),
        std::sync::atomic::AtomicUsize::new(slice.end_index),
    ));

    col()
        .key(RESULT_SCROLL_KEY)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .on_scroll_offset(move |pos: ScrollPos| {
            if let Some(cb) = &on_hydrate {
                let next = compute_virtual_slice(VirtualViewportSpec::new(
                    total_rows,
                    row_h,
                    pos.offset[1],
                    body_h,
                ));
                let prev_start = last_hydrated.0.load(std::sync::atomic::Ordering::Relaxed);
                let prev_end = last_hydrated.1.load(std::sync::atomic::Ordering::Relaxed);
                if next.start_index != prev_start || next.end_index != prev_end {
                    last_hydrated
                        .0
                        .store(next.start_index, std::sync::atomic::Ordering::Relaxed);
                    last_hydrated
                        .1
                        .store(next.end_index, std::sync::atomic::Ordering::Relaxed);
                    cb(next.start_index, next.end_index);
                }
            }
        })
        .child(list)
}

#[allow(clippy::too_many_arguments)]
fn build_result_row(
    state: &NanoSearchState,
    callbacks: &NanoSearchCallbacks,
    item: &NanoSearchRowItem,
    row_idx: usize,
    row_h: f32,
    theme: &MacTheme,
    colors: &SearchColors,
) -> El {
    let palette = theme.palette();
    let is_selected = state.selected_index == Some(row_idx);
    let active_sel = is_selected && state.active;
    let is_zebra = row_idx % 2 == 1;

    let bg = if active_sel {
        colors.row_selected_bg
    } else if is_selected {
        colors.row_selected_inactive_bg
    } else if is_zebra {
        colors.row_zebra_bg
    } else {
        Color::TRANSPARENT
    };

    let primary_fg = if active_sel {
        Color::WHITE
    } else if item.is_hidden {
        palette.label_tertiary
    } else {
        palette.label_primary
    };
    let secondary_fg = if active_sel {
        Color::WHITE.alpha(0.86)
    } else {
        palette.label_secondary
    };

    let size_w = state.column_widths[2].clamp(72.0, 140.0);
    let mod_w = state.column_widths[3].clamp(108.0, 190.0);
    let icon_sz = if state.compact_rows { 16.0 } else { 18.0 };

    let name_col = row()
        .grow(1.15)
        .shrink()
        .min_w(120.0)
        .px(10.0)
        .gap(7.0)
        .center_y()
        .child(build_item_icon(item, icon_sz, active_sel, colors))
        .child(render_highlighted_line(
            &item.name,
            &item.name_spans,
            12.5,
            if item.is_dir { 560.0 } else { 460.0 },
            primary_fg,
            active_sel,
            colors,
        ));

    let path_col = row()
        .grow(1.0)
        .shrink()
        .min_w(120.0)
        .px(10.0)
        .center_y()
        .child(render_highlighted_line(
            &item.parent_path,
            &item.path_spans,
            11.5,
            420.0,
            secondary_fg,
            active_sel,
            colors,
        ));

    let size_label = format_file_size(item.size_bytes, item.is_dir);
    let size_col = row()
        .w(size_w)
        .px(10.0)
        .center_y()
        .child(spacer())
        .child(
            text(size_label)
                .font(TextStyle::new(11.5, 430.0))
                .color(secondary_fg)
                .truncate(),
        );

    let mod_col = row().w(mod_w).px(10.0).center_y().child(
        text(&item.modified_label)
            .font(TextStyle::new(11.5, 430.0))
            .color(secondary_fg)
            .truncate(),
    );

    let on_select = callbacks.on_select_row.clone();
    let on_select_ctx = callbacks.on_select_row.clone();
    let on_open = callbacks.on_open_row.clone();

    let pill = row()
        .key(format!("nanosearch-row-{row_idx}"))
        .role("listitem")
        .label(&item.name)
        .w_full()
        .h(row_h)
        .radius(ROW_RADIUS_DIP)
        .continuous_corners()
        .center_y()
        .fill(bg)
        .hover(if is_selected { bg } else { colors.row_hover_bg })
        .hit()
        .no_window_drag()
        .on_press(move |st: &mut NanoSearchState, tx: &mut Tx| {
            st.dismiss_popups();
            st.selected_index = Some(row_idx);
            tx.focus(SEARCH_ROOT_KEY, false);
            if let Some(cb) = &on_select {
                cb(row_idx);
            }
        })
        .on_double_press(move |st: &mut NanoSearchState, tx: &mut Tx| {
            st.dismiss_popups();
            st.selected_index = Some(row_idx);
            tx.focus(SEARCH_ROOT_KEY, false);
            if let Some(cb) = &on_open {
                cb(row_idx);
            }
        })
        .on_secondary_press(
            move |st: &mut NanoSearchState, press: PointerPress, tx: &mut Tx| {
                st.syntax_popover_open = false;
                st.selected_index = Some(row_idx);
                st.context_menu_open = true;
                st.context_menu_pos = [press.x, press.y];
                tx.focus(SEARCH_ROOT_KEY, false);
                if let Some(cb) = &on_select_ctx {
                    cb(row_idx);
                }
            },
        )
        .child(name_col)
        .child(path_col)
        .child(size_col)
        .child(mod_col);

    row()
        .key(format!("nanosearch-row-wrap-{row_idx}"))
        .w_full()
        .px(ROW_INSET_X_DIP)
        .child(pill)
}

#[allow(clippy::too_many_arguments)]
fn render_highlighted_line(
    value: &str,
    spans: &[NanoSearchSpan],
    font_size: f32,
    base_weight: f32,
    base_color: Color,
    active_sel: bool,
    colors: &SearchColors,
) -> El {
    let segments = split_highlight_segments(value, spans);
    let has_highlight = segments.iter().any(|seg| seg.highlighted);
    if !has_highlight {
        return text(value)
            .font(TextStyle::new(font_size, base_weight))
            .color(base_color)
            .truncate()
            .grow(1.0)
            .shrink();
    }

    let hl_bg = if active_sel {
        colors.match_highlight_selected_bg
    } else {
        colors.match_highlight_bg
    };
    let hl_fg = if active_sel {
        colors.match_highlight_selected_fg
    } else {
        colors.match_highlight_fg
    };

    let mut line = row()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .center_y()
        .clip_x();

    for seg in segments {
        if seg.highlighted {
            line = line.child(
                el().px(2.0)
                    .radius(3.0)
                    .fill(hl_bg)
                    .child(
                        text(seg.text)
                            .font(TextStyle::new(font_size, 650.0))
                            .color(hl_fg),
                    ),
            );
        } else {
            line = line.child(
                text(seg.text)
                    .font(TextStyle::new(font_size, base_weight))
                    .color(base_color),
            );
        }
    }
    line
}

fn build_empty_state(state: &NanoSearchState, s: &SearchStrings, theme: &MacTheme) -> El {
    let palette = theme.palette();
    let (title, subtitle) = if state.query.trim().is_empty() {
        (s.empty_start_hint, s.empty_no_results_hint)
    } else {
        (s.empty_no_results, s.empty_no_results_hint)
    };

    col()
        .key("nanosearch-empty-state")
        .w_full()
        .grow(1.0)
        .center()
        .gap(8.0)
        .padding(24.0)
        .child(
            icon(&MacIcon::SEARCH, 30.0)
                .color(palette.label_quaternary)
                .a11y_hidden(),
        )
        .child(
            text(title)
                .font(TextStyle::new(13.5, 560.0))
                .color(palette.label_secondary),
        )
        .child(
            text(subtitle)
                .font(TextStyle::new(11.5, 440.0))
                .color(palette.label_tertiary),
        )
}
