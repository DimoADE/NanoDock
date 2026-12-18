//! macOS cascading Miller Columns view and reusable metadata inspector/preview pane.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use macos_kit::icons::MacIcon;
use macos_kit::{MacTheme, VirtualViewportSpec, compute_virtual_slice};
use rune::{
    Color, El, PointerPress, ScrollPos, ScrollSpec, TextStyle, Tx, col, el, icon, row, spacer,
    text,
};

use crate::colors::FilesColors;
use crate::i18n::files::files_strings;

use super::content_list::collect_context_paths;
use super::drag::{
    OUTBOUND_DRAG_SOURCE_OPACITY, attach_entry_drag, is_outbound_dragging_path,
};
use super::entry_icon::build_entry_icon_slot;
use super::model::{
    FilesAction, FilesColumnPreview, FilesContextMenuState, FilesEntryItem, FilesTabState,
};
use super::state::NanoFilesState;

const MILLER_COLUMN_W_DIP: f32 = 220.0;
const MILLER_ROW_H_DIP: f32 = 26.0;
const MILLER_ROW_GAP_DIP: f32 = 2.0;
pub(super) const MILLER_ROW_STRIDE_DIP: f32 = MILLER_ROW_H_DIP + MILLER_ROW_GAP_DIP;
const INSPECTOR_MIN_W_DIP: f32 = 230.0;
const MAX_COLUMN_SCROLL_ENTRIES: usize = 64;

type ColumnScrollCache = Mutex<HashMap<(usize, usize, String), f32>>;

fn column_scroll_cache() -> &'static ColumnScrollCache {
    static CACHE: OnceLock<ColumnScrollCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn read_column_scroll_offset(
    pane_idx: usize,
    level_idx: usize,
    level_path: &str,
    fallback_scroll: f32,
    use_tab_scroll: bool,
) -> f32 {
    if use_tab_scroll {
        return fallback_scroll.max(0.0);
    }
    let guard = column_scroll_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    guard
        .get(&(pane_idx, level_idx, level_path.to_owned()))
        .copied()
        .unwrap_or(0.0)
        .max(0.0)
}

fn write_column_scroll_offset(pane_idx: usize, level_idx: usize, level_path: &str, offset_y: f32) {
    let mut guard = column_scroll_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if guard.len() >= MAX_COLUMN_SCROLL_ENTRIES {
        guard.clear();
    }
    guard.insert(
        (pane_idx, level_idx, level_path.to_owned()),
        offset_y.max(0.0),
    );
}

/// Builds the cascading Miller columns view with trailing metadata preview column.
pub fn build_columns_view(
    state: &NanoFilesState,
    pane_idx: usize,
    tab: &FilesTabState,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let mut columns_row = row()
        .key(format!("nanofiles-cols-p{pane_idx}"))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(colors.content_bg);

    if tab.column_levels.is_empty() {
        let selected_path = tab
            .selected_ids
            .first()
            .and_then(|id| tab.entries.iter().find(|e| &e.id == id))
            .map(|e| e.path.as_str());
        columns_row = columns_row
            .child(build_single_column(
                state,
                pane_idx,
                0,
                &tab.path,
                &tab.entries,
                selected_path,
                tab.scroll_offset,
                true,
                theme,
                colors,
            ))
            .child(
                el().w(theme.hairline_dip())
                    .h_full()
                    .fill(colors.column_divider)
                    .a11y_hidden(),
            );
    } else {
        for (level_idx, level) in tab.column_levels.iter().enumerate() {
            columns_row = columns_row
                .child(build_single_column(
                    state,
                    pane_idx,
                    level_idx,
                    &level.path,
                    &level.entries,
                    level.selected_path.as_deref(),
                    tab.scroll_offset,
                    false,
                    theme,
                    colors,
                ))
                .child(
                    el().w(theme.hairline_dip())
                        .h_full()
                        .fill(colors.column_divider)
                        .a11y_hidden(),
                );
        }
    }

    let preview = state.selected_preview();
    columns_row.child(build_inspector_panel(
        state,
        preview.as_ref(),
        None,
        theme,
        colors,
    ))
}

#[allow(clippy::too_many_arguments)]
fn build_single_column(
    state: &NanoFilesState,
    pane_idx: usize,
    level_idx: usize,
    level_path: &str,
    entries: &[FilesEntryItem],
    selected_path: Option<&str>,
    tab_scroll_offset: f32,
    use_tab_scroll: bool,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let viewport_h = state.viewport_height.max(120.0);
    let scroll_y = read_column_scroll_offset(
        pane_idx,
        level_idx,
        level_path,
        tab_scroll_offset,
        use_tab_scroll,
    );
    let slice = compute_virtual_slice(VirtualViewportSpec::new(
        entries.len(),
        MILLER_ROW_STRIDE_DIP,
        scroll_y,
        viewport_h,
    ));

    let mut list = col()
        .key(format!("nanofiles-col-list-p{pane_idx}-{level_idx}"))
        .role("list")
        .w_full()
        .padding(6.0)
        .gap(MILLER_ROW_GAP_DIP);

    if slice.top_spacer_height > 0.0 {
        list = list.child(
            el().key(format!("nanofiles-col-vtop-p{pane_idx}-{level_idx}"))
                .w_full()
                .h(slice.top_spacer_height)
                .a11y_hidden(),
        );
    }

    let tab = state.pane(pane_idx).current_tab();
    let active_level = tab.is_some_and(|t| t.path == level_path);
    let selected = tab.map(|t| super::content_list::SelectionLookup::new(&t.selected_ids));
    for entry_idx in slice.range() {
        let entry = &entries[entry_idx];
        let is_selected = if active_level {
            selected.as_ref().is_some_and(|sel| sel.contains(&entry.id))
        } else {
            selected_path.is_some_and(|p| p.eq_ignore_ascii_case(&entry.path))
        };
        list = list.child(build_column_row(
            state,
            pane_idx,
            level_idx,
            entry_idx,
            entry,
            is_selected,
            active_level,
            theme,
            colors,
        ));
    }

    if slice.bottom_spacer_height > 0.0 {
        list = list.child(
            el().key(format!("nanofiles-col-vbot-p{pane_idx}-{level_idx}"))
                .w_full()
                .h(slice.bottom_spacer_height)
                .a11y_hidden(),
        );
    }

    let on_action = state.on_action.clone();
    let entry_count = entries.len();
    let last_window = Arc::new(Mutex::new((slice.start, slice.end)));
    let col_path = level_path.to_owned();

    col()
        .key(format!("nanofiles-col-p{pane_idx}-{level_idx}"))
        .w(MILLER_COLUMN_W_DIP)
        .h_full()
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .on_scroll_offset(move |pos: ScrollPos| {
            let offset_y = pos.offset[1].max(0.0);
            let next = compute_virtual_slice(VirtualViewportSpec::new(
                entry_count,
                MILLER_ROW_STRIDE_DIP,
                offset_y,
                viewport_h,
            ));
            let next_win = (next.start, next.end);
            let mut prev_win = last_window.lock().unwrap_or_else(|e| e.into_inner());
            if *prev_win != next_win {
                *prev_win = next_win;
                if !use_tab_scroll {
                    write_column_scroll_offset(pane_idx, level_idx, &col_path, offset_y);
                }
                if let Some(cb) = &on_action {
                    cb(FilesAction::UpdateScrollOffset(pane_idx, offset_y));
                }
            }
        })
        .child(list)
}

#[allow(clippy::too_many_arguments)]
fn build_column_row(
    state: &NanoFilesState,
    pane_idx: usize,
    level_idx: usize,
    entry_idx: usize,
    entry: &FilesEntryItem,
    is_selected: bool,
    active_level: bool,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let palette = theme.palette();
    let active_sel = is_selected && state.window_active && state.active_pane == pane_idx;
    let bg = if active_sel {
        colors.row_selected_bg
    } else if is_selected {
        colors.row_selected_inactive_bg
    } else {
        Color::TRANSPARENT
    };
    let fg = if active_sel {
        Color::WHITE
    } else {
        palette.label_primary
    };

    let nav_path = entry.path.clone();
    let open_path = entry.path.clone();
    let ctx_path = entry.path.clone();
    let drag_path = entry.path.clone();
    let entry_id = entry.id.clone();
    let drag_id = entry.id.clone();
    let drag_is_dir = entry.is_dir;
    let is_dir = entry.is_dir || entry.is_archive;
    let is_dragging = is_outbound_dragging_path(state, &entry.path);

    let mut r = attach_entry_drag(
        row()
            .key(format!(
                "nanofiles-col-row-p{pane_idx}-{level_idx}-{entry_idx}"
            ))
            .role("listitem")
            .label(&entry.display_name)
            .w_full()
            .h(MILLER_ROW_H_DIP)
            .px(7.0)
            .gap(6.0)
            .radius(6.0)
            .center_y()
            .fill(bg)
            .opacity(if is_dragging {
                OUTBOUND_DRAG_SOURCE_OPACITY
            } else {
                1.0
            })
            .hover(if is_selected { bg } else { colors.row_hover_bg })
            .hit()
            .no_window_drag(),
        pane_idx,
        drag_id,
        drag_path,
        drag_is_dir,
    )
        .on_press(move |st: &mut NanoFilesState, tx: &mut Tx| {
            st.dismiss_popups();
            st.active_pane = pane_idx;
            if is_dir {
                st.dispatch(FilesAction::Navigate(pane_idx, nav_path.clone()));
            } else {
                let mods = tx.mods();
                st.dispatch(FilesAction::SelectEntry {
                    pane: pane_idx,
                    index: entry_idx,
                    ctrl: mods.ctrl || mods.cmd,
                    shift: mods.shift,
                });
            }
        })
        .on_double_press(move |st: &mut NanoFilesState, _tx: &mut Tx| {
            st.dismiss_popups();
            st.active_pane = pane_idx;
            st.dispatch(FilesAction::OpenEntry(pane_idx, open_path.clone()));
        })
        .on_secondary_press(
            move |st: &mut NanoFilesState, press: PointerPress, _tx: &mut Tx| {
                st.active_pane = pane_idx;
                let paths = collect_context_paths(st, pane_idx, &entry_id, &ctx_path);
                let ctx = FilesContextMenuState {
                    open: true,
                    x_dip: press.x,
                    y_dip: press.y,
                    target_paths: paths,
                    is_background: false,
                    ..Default::default()
                };
                st.context_menu = ctx.clone();
                st.dispatch(FilesAction::OpenContextMenu(ctx));
            },
        )
        .children(super::content_list::item_checkbox(
            state, pane_idx, entry_idx, is_selected, &entry.display_name, theme,
        ).filter(|_| active_level))
        .child(build_entry_icon_slot(
            entry.thumbnail.as_ref(),
            entry.icon_kind,
            16.0,
            active_sel,
            colors,
            theme,
        ))
        .child(
            text(&entry.display_name)
                .font(TextStyle::new(
                    12.0,
                    if entry.is_dir { 520.0 } else { 440.0 },
                ))
                .color(fg)
                .truncate()
                .grow(1.0)
                .shrink(),
        );

    if is_dir {
        r = r.child(
            icon(&MacIcon::CHEVRON_RIGHT, 9.5)
                .color(if active_sel {
                    Color::WHITE.alpha(0.88)
                } else {
                    palette.label_tertiary
                })
                .a11y_hidden(),
        );
    }
    state.drop_bounds.folder(r, &entry.path, entry.is_dir)
}

/// Builds the trailing metadata preview panel shared by Miller Columns view and the toggleable
/// right-hand inspector sidebar.
pub fn build_inspector_panel(
    state: &NanoFilesState,
    preview: Option<&FilesColumnPreview>,
    fixed_width: Option<f32>,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let s = files_strings(state.locale);
    let palette = theme.palette();

    let mut panel = col()
        .key("nanofiles-inspector-panel")
        .h_full()
        .min_h(0.0)
        .padding(16.0)
        .gap(12.0)
        .fill(colors.content_bg);

    panel = if let Some(w) = fixed_width {
        panel.w(w)
    } else {
        panel.grow(1.0).min_w(INSPECTOR_MIN_W_DIP)
    };

    let Some(item) = preview else {
        return panel.center().child(
            text(s.preview_no_selection)
                .font(TextStyle::new(12.5, 450.0))
                .color(palette.label_tertiary),
        );
    };

    let hero = el()
        .w_full()
        .h(124.0)
        .radius(12.0)
        .continuous_corners()
        .fill(if item.thumbnail.is_some() {
            colors.grid_thumb_bg
        } else {
            Color::TRANSPARENT
        })
        .center()
        .child(build_entry_icon_slot(
            item.thumbnail.as_ref(),
            item.icon_kind,
            68.0,
            false,
            colors,
            theme,
        ));

    let meta_row = |label: &str, value: &str| {
        row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(
                text(label)
                    .font(TextStyle::new(11.5, 500.0))
                    .color(palette.label_tertiary),
            )
            .child(spacer())
            .child(
                text(value)
                    .font(TextStyle::new(11.5, 460.0))
                    .color(palette.label_primary)
                    .truncate(),
            )
    };

    let mut details = col()
        .w_full()
        .gap(6.0)
        .child(meta_row(s.ql_kind, &item.kind_label))
        .child(meta_row(s.ql_size, &item.size_label))
        .child(meta_row(s.ql_modified, &item.modified_label));
    if let Some(note) = &item.detail_note {
        details = details.child(
            text(note)
                .font(TextStyle::new(11.0, 420.0))
                .color(palette.label_secondary),
        );
    }

    panel
        .child(hero)
        .child(
            text(&item.title)
                .font(TextStyle::new(14.0, 620.0))
                .color(palette.label_primary)
                .max_lines(2)
                .truncate(),
        )
        .child(el().w_full().h(theme.hairline_dip()).fill(colors.hairline))
        .child(details)
        .child(spacer())
}
