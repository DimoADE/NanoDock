//! Top-level declarative Liquid Glass window view and keyboard shortcut router for NanoFiles.

use macos_kit::MacTheme;
use macos_kit::overlay_host::DualPlaneOverlayHost;
use macos_kit::tokens::sizes::WINDOW_CORNER_RADIUS_DIP;
use rune::{Cx, El, Key, KeyEvent, TextEdit, Tx, col, el, row};

use shell_ui::colors::{FilesColors, files_colors};

use super::command_bar::build_command_bar;
use super::compare_view::build_folder_compare_panel;
use super::content_columns::{build_columns_view, build_inspector_panel};
use super::content_grid::build_grid_view;
use super::content_list::build_list_view;
use super::context_menu::{build_context_menu_overlay, dispatch_item_command};
use super::dialogs::build_dialog_overlay;
use super::drag::build_internal_drag_overlay;
use super::marquee::build_marquee_overlay;
use super::menus::build_toolbar_menu_overlay;
use super::model::{
    FilesAction, FilesDialogAction, FilesFileOpAction, FilesNavAction, FilesSelectionAction, FilesShelfAction, FilesTabAction, FilesViewAction, FilesWindowAction, FilesContextCommand, FilesDialogState, FilesViewMode, NANOFILES_COMMAND_BAR_HEIGHT_DIP,
    NANOFILES_TAB_BAR_HEIGHT_DIP, NANOFILES_TOOLBAR_HEIGHT_DIP,
};
use super::op_toasts::{
    build_acl_takeover_banner, build_op_toast_stack, build_uac_continuation_banner,
};
use super::properties_window::{
    PropertiesExpectedHashInput, PropertiesModalEvent, build_properties_overlay_with_input,
};
use super::quick_look::build_quick_look_overlay;
use super::sidebar::{build_sidebar, build_sidebar_expand_button};
use super::state::NanoFilesState;
use super::tab_bar::{build_top_tab_bar, should_show_top_tab_bar};
use super::toolbar::build_toolbar;
use super::transfers::build_transfer_popover_overlay;
use super::win_controls::build_win_controls;

const INSPECTOR_SIDEBAR_W_DIP: f32 = 248.0;

/// Builds the complete declarative Liquid Glass Rune UI tree for a NanoFiles window.
pub fn files_view(state: &NanoFilesState, cx: &mut Cx<NanoFilesState>) -> El {
    cx.zoom(shell_ui::tokens::shell_scale() as f32);
    let (win_w, win_h) = cx.window_size();
    let theme = MacTheme {
        dark: state.dark,
        dpi_scale: cx.env().scale,
        reduce_transparency: state.reduce_transparency,
        ..Default::default()
    };
    let ink = if theme.dark { rune::Color::WHITE } else { rune::Color::BLACK };
    cx.help_look(
        rune::HelpLook::system(theme.dark)
            .fill(theme.window_bg())
            .ink(theme.palette().label_primary)
            .font(rune::TextStyle::new(11.5, 510.0))
            .padding(8.0, 4.0)
            .ring(theme.hairline_dip(), ink.alpha(0.18))
            .radius(6.0)
            .side(rune::Side::Bottom)
            .arrow(0.0)
            .gap(5.0)
            .delay(0.55)
            .skip_delay(0.4)
            .shadows([rune::Shadow::core_animation(0.0, 2.0, 5.0, rune::Color::BLACK.alpha(0.14))]),
    );
    let colors = files_colors(state.dark, state.reduce_transparency);

    let top_tabs = build_top_tab_bar(state, &theme, &colors);
    let top_tabs_h = if should_show_top_tab_bar(state) {
        NANOFILES_TAB_BAR_HEIGHT_DIP
    } else {
        0.0
    };
    let header_h = top_tabs_h + NANOFILES_TOOLBAR_HEIGHT_DIP + NANOFILES_COMMAND_BAR_HEIGHT_DIP;

    let sidebar_el = if state.sidebar_collapsed {
        state.drop_bounds.clear_sidebar();
        None
    } else {
        Some(build_sidebar(state, &theme, &colors))
    };
    let toolbar_el = build_toolbar(state, &theme, &colors);
    let show_commands = !state.active_tab().is_some_and(|t| t.is_home);

    let content_w = (win_w - state.effective_sidebar_width()).max(240.0);
    let effective_h = if state.viewport_height > 120.0 {
        state.viewport_height
    } else {
        (win_h - header_h).max(160.0)
    };

    let workspace = build_workspace_panes(state, content_w, effective_h, &theme, &colors);

    let mut main_col = col()
        .key("nanofiles-main-col")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .min_h(0.0);

    if let Some(tabs_bar) = top_tabs {
        main_col = main_col.child(tabs_bar);
    }

    main_col = main_col.child(toolbar_el);
    if show_commands {
        main_col = main_col.child(build_command_bar(state, &theme, &colors));
        if let Some(search_bar_el) = build_active_search_bar(state, &theme, &colors) {
            main_col = main_col.child(search_bar_el);
        }
    }
    if state.active_tab().is_some_and(|t| t.is_archive_view)
        && (state.archive_enabled || state.active_tab().is_some_and(|t| t.is_archive_writable))
    {
        main_col = main_col.child(build_archive_browse_banner(state, &theme, &colors));
    }
    if let Some(uac) = state.uac_continuation.as_ref().and_then(|u| {
        build_uac_continuation_banner(u, &theme, &colors, state.locale, |st: &mut NanoFilesState, ev| {
            st.dispatch(FilesAction::FileOp(FilesFileOpAction::UacContinuationEvent(ev)));
        })
    }) {
        main_col = main_col.child(row().w_full().px(12.0).pt(8.0).child(uac));
    }
    if let Some(cmp) = state.folder_compare.as_ref().and_then(|c| {
        build_folder_compare_panel(c, &theme, &colors, state.locale, |st: &mut NanoFilesState, ev| {
            st.dispatch(FilesAction::FileOp(FilesFileOpAction::FolderCompareEvent(ev)));
        })
    }) {
        main_col = main_col.child(cmp);
    } else if let Some(acl) = state.acl_takeover_banner.as_ref().and_then(|a| {
        build_acl_takeover_banner(a, &theme, &colors, state.locale, |st: &mut NanoFilesState, ev| {
            st.dispatch(FilesAction::FileOp(FilesFileOpAction::AclTakeoverEvent(ev)));
        })
    }) {
        main_col = main_col.child(acl);
    } else {
        main_col = main_col.child(workspace);
    }

    let shell = build_window_shell(state, sidebar_el, main_col, &theme, &colors);
    let overlays = build_files_overlays(state, header_h, win_w, win_h, &theme, &colors);

    shell_ui::settings_window::window_frame(shell, overlays.build_layers(), &theme)
        .key("nanofiles-root")
        .focusable(true)
        .no_focus_ring()
        .on_mount(|_st: &mut NanoFilesState, tx: &mut Tx| {
            tx.focus("nanofiles-root", false);
        })
        .on_key_preview(handle_files_key_shortcut)
}

fn build_files_overlays(
    state: &NanoFilesState,
    header_h: f32,
    win_w: f32,
    win_h: f32,
    theme: &MacTheme,
    colors: &FilesColors,
) -> DualPlaneOverlayHost {
    let mut overlays = DualPlaneOverlayHost::new(header_h);
    if let Some(dialog_el) = build_dialog_overlay(state, theme, colors) {
        overlays.push_dialog_modal(dialog_el);
    }
    if let Some(props_el) = state.properties_modal.as_ref().and_then(|p| {
        build_properties_overlay_with_input(
            p,
            (win_w, win_h),
            theme,
            colors,
            state.locale,
            PropertiesExpectedHashInput {
                edit: &state.properties_expected_hash_input,
                lens: |st: &mut NanoFilesState| &mut st.properties_expected_hash_input,
            },
            |st: &mut NanoFilesState, ev| {
                st.dispatch(FilesAction::FileOp(FilesFileOpAction::PropertiesEvent(ev)));
            },
        )
    }) {
        overlays.push_dialog_modal(props_el);
    }
    if let Some(ql_el) = build_quick_look_overlay(state, win_w, win_h, theme, colors) {
        overlays.push_dialog_modal(ql_el);
    }
    if let Some(pal_el) = super::palette::build_palette_overlay(
        &state.palette,
        state.locale,
        theme,
        colors,
        |st: &mut NanoFilesState| &mut st.palette.input_edit,
        super::search_highlight::handle_palette_event,
    ) {
        overlays.push_dialog_modal(pal_el);
    }
    if let Some(xfer_el) = build_transfer_popover_overlay(state, win_w, win_h, theme, colors) {
        overlays.push_topmost(xfer_el);
    }
    if let Some(toast_el) = build_op_toast_stack(
        &state.op_toasts,
        win_w,
        win_h,
        theme,
        colors,
        state.locale,
        |st: &mut NanoFilesState, ev| {
            st.dispatch(FilesAction::FileOp(FilesFileOpAction::OpToastEvent(ev)));
        },
    ) {
        overlays.push_topmost(toast_el);
    }
    if let Some(menu_el) = build_toolbar_menu_overlay(state, win_w, win_h, theme) {
        overlays.push_topmost(menu_el);
    }
    if let Some(ctx_el) = build_context_menu_overlay(state, win_w, win_h, theme) {
        overlays.push_topmost(ctx_el);
    }
    if let Some(marquee_el) = build_marquee_overlay(state, colors) {
        overlays.push_topmost(marquee_el);
    }
    if let Some(drag_el) = build_internal_drag_overlay(state, win_w, win_h, theme, colors) {
        overlays.push_topmost(drag_el);
    }
    overlays
}

fn build_active_search_bar(
    state: &NanoFilesState,
    theme: &MacTheme,
    colors: &FilesColors,
) -> Option<El> {
    let show_search_bar = state.search_active
        || !state.search_query.is_empty()
        || state.active_tab().is_some_and(|t| t.search_active);
    if !show_search_bar {
        return None;
    }
    let empty_tokens: &[super::search_bar::SearchFilterToken] = &[];
    let props = match state.active_tab() {
        Some(tab) => super::search_bar::FilesSearchBarProps {
            scope: tab.search_scope,
            category: tab.search_category,
            tokens: &tab.search_tokens,
            use_regex: tab.search_use_regex,
            match_case: tab.search_match_case,
            is_similar_fallback: tab.search_is_similar,
            is_streaming: tab.search_streaming,
            filter_menu_open: tab.search_filter_menu_open,
            can_save_smart_folder: !state.search_query.trim().is_empty(),
        },
        None => super::search_bar::FilesSearchBarProps {
            scope: super::search_bar::SearchScope::CurrentFolder,
            category: super::search_bar::SearchCategoryFilter::All,
            tokens: empty_tokens,
            use_regex: false,
            match_case: false,
            is_similar_fallback: false,
            is_streaming: false,
            filter_menu_open: false,
            can_save_smart_folder: false,
        },
    };
    Some(super::search_bar::build_search_bar(
        &props,
        state.locale,
        theme,
        colors,
        super::search_highlight::handle_search_bar_event,
    ))
}

fn build_archive_browse_banner(
    state: &NanoFilesState,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let s = shell_ui::i18n::archive::archive_strings(state.locale);
    let fs_copy = shell_ui::i18n::files::files_strings(state.locale);
    let pal = theme.palette();
    let accent = theme.accent_color();
    let pane = state.active_pane;
    let is_writable = state.active_tab().is_some_and(|t| t.is_archive_writable);
    let banner_bg = accent.alpha(if theme.dark { 0.14 } else { 0.10 });
    let hairline = theme.hairline_dip();
    let mut bar = row()
        .key("nanofiles-archive-banner")
        .w_full()
        .h(32.0)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .fill(banner_bg)
        .child(
            rune::icon(&macos_kit::icons::MacIcon::ARCHIVE_BOX, 14.0)
                .color(accent)
                .a11y_hidden(),
        )
        .child(
            rune::text(s.files_archive_banner)
                .font(rune::TextStyle::new(12.0, 560.0))
                .color(pal.label_primary),
        );
    if is_writable {
        bar = bar
            .child(
                row()
                    .key("nanofiles-archive-writable-badge")
                    .h(20.0)
                    .px(7.0)
                    .radius(5.0)
                    .center_y()
                    .fill(colors.archive_writable_badge_bg)
                    .child(
                        rune::text(fs_copy.archive_writable_badge)
                            .font(rune::TextStyle::new(10.5, 620.0))
                            .color(colors.archive_writable_badge_fg),
                    ),
            )
            .child(
                rune::text(fs_copy.archive_drop_hint)
                    .font(rune::TextStyle::new(11.0, 440.0))
                    .color(pal.label_secondary)
                    .truncate(),
            );
    }
    bar = bar.child(rune::spacer());
    if state.archive_enabled {
        bar = bar
            .child(
                row()
                    .key("nanofiles-archive-banner-extract")
                    .h(22.0)
                    .px(10.0)
                    .gap(5.0)
                    .center_y()
                    .radius(6.0)
                    .fill(accent)
                    .on_press(move |st: &mut NanoFilesState| {
                        st.dispatch(FilesAction::Nav(FilesNavAction::ArchiveExtractCurrent(pane)));
                    })
                    .child(
                        rune::icon(&macos_kit::icons::MacIcon::ARCHIVE_EXTRACT, 12.0)
                            .color(rune::Color::WHITE)
                            .a11y_hidden(),
                    )
                    .child(
                        rune::text(s.smart_extract)
                            .font(rune::TextStyle::new(11.5, 560.0))
                            .color(rune::Color::WHITE),
                    ),
            )
            .child(
                row()
                    .key("nanofiles-archive-banner-open")
                    .h(22.0)
                    .px(10.0)
                    .gap(5.0)
                    .center_y()
                    .radius(6.0)
                    .fill(colors.tab_strip_bg)
                    .border(hairline, colors.hairline)
                    .on_press(move |st: &mut NanoFilesState| {
                        st.dispatch(FilesAction::Nav(FilesNavAction::ArchiveOpenCurrent(pane)));
                    })
                    .child(
                        rune::icon(&macos_kit::icons::MacIcon::ARCHIVE_BOX, 12.0)
                            .color(pal.label_primary)
                            .a11y_hidden(),
                    )
                    .child(
                        rune::text(s.open_in_nanoarchive)
                            .font(rune::TextStyle::new(11.5, 520.0))
                            .color(pal.label_primary),
                    ),
            );
    }
    col()
        .key("nanofiles-archive-banner-wrap")
        .w_full()
        .child(bar)
        .child(el().w_full().h(hairline).fill(colors.hairline).a11y_hidden())
}

fn build_window_shell(
    state: &NanoFilesState,
    sidebar_el: Option<El>,
    main_col: El,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let body_row = match sidebar_el {
        Some(sidebar) if state.sidebar_on_right => row()
            .w_full()
            .h_full()
            .min_h(0.0)
            .child(main_col)
            .child(
                el().key("nanofiles-sidebar-divider")
                    .w(theme.hairline_dip())
                    .h_full()
                    .fill(colors.column_divider)
                    .a11y_hidden(),
            )
            .child(sidebar),
        Some(sidebar) => row()
            .w_full()
            .h_full()
            .min_h(0.0)
            .child(sidebar)
            .child(main_col),
        None => row().w_full().h_full().min_h(0.0).child(main_col),
    };

    let mut inner = el()
        .key("nanofiles-window-clip")
        .w_full()
        .h_full()
        .radius(WINDOW_CORNER_RADIUS_DIP)
        .continuous_corners()
        .clip_rounded(WINDOW_CORNER_RADIUS_DIP)
        .child(body_row);

    if state.sidebar_hosts_win_controls() {
        inner = inner.child(
            row()
                .key("nanofiles-win-controls-top-right")
                .pin(None, Some(13.0), Some(16.0), None)
                .child(build_win_controls(state, theme, colors)),
        );
    }

    if state.sidebar_collapsed {
        let expand_pin = if state.sidebar_on_right {
            row()
                .key("nanofiles-sidebar-expand-wrap")
                .pin(None, None, Some(12.0), Some(12.0))
                .child(build_sidebar_expand_button(state, theme, colors))
        } else {
            row()
                .key("nanofiles-sidebar-expand-wrap")
                .pin(Some(12.0), None, None, Some(12.0))
                .child(build_sidebar_expand_button(state, theme, colors))
        };
        inner = inner.child(expand_pin);
    }

    el()
        .key("nanofiles-window")
        .w_full()
        .h_full()
        .radius(WINDOW_CORNER_RADIUS_DIP)
        .continuous_corners()
        .fill(theme.window_bg())
        .child(inner)
}

fn build_workspace_panes(
    state: &NanoFilesState,
    content_w: f32,
    viewport_h: f32,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let show_inspector = state.inspector_visible && state.view_mode != FilesViewMode::Columns;
    let panes_w = if show_inspector {
        (content_w - INSPECTOR_SIDEBAR_W_DIP).max(200.0)
    } else {
        content_w
    };

    let panes_el = build_single_pane(state, 0, panes_w, viewport_h, theme, colors);

    if !show_inspector {
        return panes_el;
    }

    let preview = state.selected_preview();
    row()
        .key("nanofiles-workspace-with-inspector")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(panes_el)
        .child(
            el().w(theme.hairline_dip())
                .h_full()
                .fill(colors.column_divider)
                .a11y_hidden(),
        )
        .child(build_inspector_panel(
            state,
            preview.as_ref(),
            Some(INSPECTOR_SIDEBAR_W_DIP),
            INSPECTOR_SIDEBAR_W_DIP,
            viewport_h,
            theme,
            colors,
        ))
}

#[allow(clippy::too_many_arguments)]
fn build_single_pane(
    state: &NanoFilesState,
    pane_idx: usize,
    pane_w: f32,
    viewport_h: f32,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    state.drop_bounds.begin_content();
    let content = if state.active_tab().is_some_and(|tab| tab.is_home) {
        super::home::build_home(state, pane_w, theme, colors)
    } else if let Some(tab) = state.pane(pane_idx).current_tab() {
        match state.view_mode {
            FilesViewMode::List => build_list_view(state, pane_idx, tab, viewport_h, theme, colors),
            FilesViewMode::Grid => {
                build_grid_view(state, pane_idx, tab, pane_w, viewport_h, theme, colors)
            }
            FilesViewMode::Columns => {
                build_columns_view(state, pane_idx, tab, pane_w, viewport_h, theme, colors)
            }
        }
    } else {
        el().w_full().grow(1.0).fill(colors.content_bg)
    };

    let mut pane_col = col()
        .key(format!("nanofiles-pane-{pane_idx}"))
        .on_layout_tx(move |st: &mut NanoFilesState, rect, tx| {
            st.drop_bounds.set_pane(rect, tx.scale());
            tx.live_only();
        })
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .min_h(0.0);

    if state.active_pane == pane_idx
        && let Some(tab) = state.active_tab()
    {
        if let Some((generation, _)) = tab.pending_reveal.as_ref() {
            let generation = *generation;
            let tab_id = tab.id;
            let index = tab.focused_index.unwrap_or_default();
            let (key, offset, _, _, _) =
                scroll_target_for_index(state, pane_idx, tab, index, pane_w, viewport_h);
            // The directory may finish loading before the first native window is ready.
            // Only acknowledge after the matching pane has mounted.
            pane_col = pane_col.child(
                el().key(format!("nanofiles-reveal-{tab_id}-{generation}"))
                    .absolute(0.0, 0.0)
                    .size(0.0, 0.0)
                    .on_mount(move |st: &mut NanoFilesState, tx: &mut Tx| {
                        if let Some(tab) = st.active_tab_mut()
                            && tab.id == tab_id
                            && let Some((id, reply)) = tab.pending_reveal.take()
                        {
                            if id == generation {
                                tab.scroll_offset = offset;
                                tx.scroll_to_instant(key.clone(), 0.0, offset);
                                let _ = reply.try_send(true);
                            } else {
                                tab.pending_reveal = Some((id, reply));
                            }
                        }
                    }),
            );
        } else if let Some((nonce, index)) = tab.pending_scroll_to {
            let tab_id = tab.id;
            let (key, centered, item_top, item_bottom, visible_h) =
                scroll_target_for_index(state, pane_idx, tab, index, pane_w, viewport_h);
            pane_col = pane_col.child(
                el().key(format!("nanofiles-scroll-to-{tab_id}-{nonce}"))
                    .absolute(0.0, 0.0)
                    .size(0.0, 0.0)
                    .on_mount(move |st: &mut NanoFilesState, tx: &mut Tx| {
                        if let Some(tab) = st.active_tab_mut()
                            && tab.id == tab_id
                            && tab.pending_scroll_to == Some((nonce, index))
                        {
                            tab.pending_scroll_to = None;
                            let cur_top = tab.scroll_offset.max(0.0);
                            let cur_bottom = cur_top + visible_h;
                            if item_top < cur_top || item_bottom > cur_bottom {
                                tab.scroll_offset = centered;
                                tx.scroll_to_instant(key.clone(), 0.0, centered);
                            }
                        }
                    }),
            );
        }
    }
    pane_col.child(content)
}

fn scroll_target_for_index(
    state: &NanoFilesState,
    pane_idx: usize,
    tab: &super::model::FilesTabState,
    index: usize,
    pane_w: f32,
    viewport_h: f32,
) -> (String, f32, f32, f32, f32) {
    let (key, row, stride, visible_h) = match state.view_mode {
        FilesViewMode::List => (
            format!("nanofiles-list-scroll-p{pane_idx}"),
            index,
            super::list_row_height_for_tab(
                state.compact_rows,
                super::search_highlight::tab_has_search_subline(tab),
            ),
            (viewport_h - super::model::NANOFILES_LIST_HEADER_HEIGHT_DIP).max(1.0),
        ),
        FilesViewMode::Grid => (
            format!("nanofiles-grid-scroll-p{pane_idx}"),
            index / super::content_grid::grid_columns(pane_w),
            super::content_grid::GRID_ROW_STRIDE_DIP,
            viewport_h.max(1.0),
        ),
        FilesViewMode::Columns => {
            let active_col = tab
                .column_levels
                .iter()
                .position(|lvl| lvl.path.eq_ignore_ascii_case(&tab.path))
                .unwrap_or(0);
            (
                format!("nanofiles-col-p{pane_idx}-{active_col}"),
                index,
                super::content_columns::MILLER_ROW_STRIDE_DIP,
                viewport_h.max(1.0),
            )
        }
    };
    let item_top = row as f32 * stride;
    let item_bottom = item_top + stride;
    let centered = (item_top - (visible_h - stride) / 2.0).max(0.0);
    (key, centered, item_top, item_bottom, visible_h)
}

/// Global keyboard shortcut handler for NanoFiles windows.
pub fn handle_files_key_shortcut(state: &mut NanoFilesState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.key == Key::Escape {
        return handle_escape_shortcut(state, tx);
    }

    let ctrl = ev.mods.ctrl || ev.mods.cmd;
    let alt = ev.mods.alt;
    let shift = ev.mods.shift;
    let pane = state.active_pane;

    // `Ctrl+W` always closes the active tab (or the window when only 1 tab remains), even if a
    // toolbar text field or context menu currently holds focus.
    if ctrl && !alt && !shift && shortcut_letter(ev) == Some('w') {
        close_active_tab_or_window(state, pane, tx);
        return true;
    }

    if ctrl
        && !alt
        && shortcut_letter(ev) == Some('p')
        && matches!(state.dialog, FilesDialogState::None)
        && state.inline_rename_path.is_none()
        && !state.path_bar_editing
    {
        let mode = if shift {
            super::palette::FilesPaletteMode::Command
        } else {
            super::palette::FilesPaletteMode::Location
        };
        super::search_highlight::trigger_open_palette(state, mode);
        tx.focus("nanofiles-palette-input", true);
        return true;
    }

    if state.context_menu.open {
        if ev.key == Key::Function(5) && !ctrl && !alt && !shift {
            state.dismiss_popups();
            state.dispatch(FilesAction::FileOp(FilesFileOpAction::CloseContextMenu));
            state.dispatch(FilesAction::Nav(FilesNavAction::Refresh(pane)));
            return true;
        }
        return handle_context_shortcut(state, ev);
    }

    // `F5` refreshes the active pane unless a modal dialog, path editor, or inline rename is active.
    if ev.key == Key::Function(5)
        && !ctrl
        && !alt
        && !shift
        && !state.path_bar_editing
        && state.inline_rename_path.is_none()
        && matches!(state.dialog, FilesDialogState::None)
    {
        state.dismiss_popups();
        state.dispatch(FilesAction::Nav(FilesNavAction::Refresh(pane)));
        return true;
    }

    // Do not hijack typing keys when a text input is focused.
    if tx.text_focused() {
        return false;
    }

    if ctrl && !alt {
        return handle_ctrl_shortcut(state, ev, pane, shift, tx);
    }

    if alt {
        match ev.key {
            Key::Left => {
                state.dispatch(FilesAction::Nav(FilesNavAction::GoBack(pane)));
                return true;
            }
            Key::Right => {
                state.dispatch(FilesAction::Nav(FilesNavAction::GoForward(pane)));
                return true;
            }
            Key::Up => {
                state.dispatch(FilesAction::Nav(FilesNavAction::GoUp(pane)));
                return true;
            }
            Key::Enter if !shift => {
                return super::search_highlight::handle_keyboard_nav_and_type_ahead(state, ev, pane);
            }
            _ => {}
        }
    }

    match &ev.key {
        Key::Text(ch) if ch == " " => {
            if state.quick_look.visible {
                state.quick_look.visible = false;
                state.dispatch(FilesAction::View(FilesViewAction::CloseQuickLook));
            } else {
                state.dispatch(FilesAction::View(FilesViewAction::ToggleQuickLook(pane)));
            }
            true
        }
        Key::Function(2) => {
            if let Some((path, is_dir)) = first_selected_entry(state) {
                state.begin_inline_rename(path.clone(), is_dir);
                tx.focus("nanofiles-inline-rename-input", false);
                state.dispatch(FilesAction::Selection(FilesSelectionAction::StartInlineRename(pane, path)));
                return true;
            }
            false
        }
        Key::Function(5) => {
            state.dismiss_popups();
            state.dispatch(FilesAction::Nav(FilesNavAction::Refresh(pane)));
            true
        }
        Key::Delete => {
            state.dispatch(FilesAction::FileOp(FilesFileOpAction::DeleteSelected {
                pane,
                permanent: shift,
            }));
            true
        }
        Key::Backspace => {
            state.dispatch(FilesAction::Nav(FilesNavAction::GoUp(pane)));
            true
        }
        _ => super::search_highlight::handle_keyboard_nav_and_type_ahead(state, ev, pane),
    }
}

fn handle_escape_shortcut(state: &mut NanoFilesState, tx: &mut Tx) -> bool {
    if state.tab_drag.take().is_some() {
        tx.cancel_pointer();
        return true;
    }
    if state.marquee.take().is_some() {
        tx.cancel_pointer();
        state.marquee_base_ids.clear();
        return true;
    }
    if state.internal_drag.is_some() {
        tx.cancel_pointer();
        state.internal_drag = None;
        state.group_hover = None;
        state.sidebar_drop_hover_path = None;
        state.shelf_drag_hover = false;
        return true;
    }
    if state.context_menu.open {
        state.dismiss_popups();
        state.dispatch(FilesAction::FileOp(FilesFileOpAction::CloseContextMenu));
        return true;
    }
    if state.path_bar_editing {
        state.path_bar_editing = false;
        tx.focus("nanofiles-root", false);
        return true;
    }
    if state.inline_rename_path.is_some() {
        state.cancel_inline_rename();
        tx.focus("nanofiles-root", false);
        return true;
    }
    if state.open_toolbar_menu.is_some() || state.show_transfer_popover {
        state.dismiss_popups();
        return true;
    }
    if state.palette.open {
        state.palette.close();
        state.dispatch(FilesAction::View(FilesViewAction::ClosePalette));
        tx.focus("nanofiles-root", false);
        return true;
    }
    if state.properties_modal.as_ref().is_some_and(|p| p.visible) {
        state.properties_modal = None;
        state.dispatch(FilesAction::FileOp(FilesFileOpAction::PropertiesEvent(
            PropertiesModalEvent::Close,
        )));
        return true;
    }
    if state.dialog != FilesDialogState::None {
        state.dialog = FilesDialogState::None;
        state.dispatch(FilesAction::Dialog(FilesDialogAction::Cancel));
        return true;
    }
    if state.quick_look.visible {
        state.quick_look.visible = false;
        state.dispatch(FilesAction::View(FilesViewAction::CloseQuickLook));
        return true;
    }
    if !state.cut_paths.is_empty() {
        state.cut_paths.clear();
        state.dispatch(FilesAction::FileOp(FilesFileOpAction::ClearCut));
        return true;
    }
    false
}

fn close_active_tab_or_window(state: &mut NanoFilesState, pane: usize, tx: &mut Tx) {
    state.dismiss_popups();
    let p = state.pane(pane);
    if p.tabs.len() > 1 {
        let active_tab = p.active_tab;
        state.dispatch(FilesAction::Tab(FilesTabAction::Close(pane, active_tab)));
    } else {
        state.dispatch(FilesAction::Window(FilesWindowAction::Close));
        tx.close_window();
    }
}

fn fold_shortcut_char(ch: char) -> char {
    if ('\u{01}'..='\u{1a}').contains(&ch) {
        ((ch as u8 - 1) + b'a') as char
    } else {
        ch.to_ascii_lowercase()
    }
}

fn shortcut_letter(ev: &KeyEvent) -> Option<char> {
    match &ev.key {
        Key::Command(c) => Some(fold_shortcut_char(*c)),
        Key::Text(txt) if txt.len() == 1 => txt.chars().next().map(fold_shortcut_char),
        _ => None,
    }
}

// A context menu owns the keyboard even when the pane has a different selection.
fn handle_context_shortcut(state: &mut NanoFilesState, ev: &KeyEvent) -> bool {
    let pane = state.active_pane;
    let ctrl = ev.mods.ctrl || ev.mods.cmd;
    let command = if ctrl && !ev.mods.shift && !ev.mods.alt {
        match shortcut_letter(ev) {
            Some('c') => FilesContextCommand::Copy,
            Some('x') => FilesContextCommand::Cut,
            Some('v') => {
                let on_shelf = state.context_menu.is_shelf_background;
                let into_folder = !on_shelf
                    && !state.context_menu.is_background
                    && !state.context_menu.from_shelf
                    && state.context_menu.target_paths.len() == 1
                    && state.are_folders(&state.context_menu.target_paths);
                if into_folder {
                    dispatch_item_command(state, pane, FilesContextCommand::Paste);
                } else {
                    state.dismiss_popups();
                    state.dispatch(if on_shelf {
                        FilesAction::Shelf(FilesShelfAction::ReadClipboard)
                    } else {
                        FilesAction::FileOp(FilesFileOpAction::Paste(pane))
                    });
                }
                return true;
            }
            _ => return false,
        }
    } else if !ctrl && !ev.mods.alt {
        match &ev.key {
            Key::Text(ch) if ch == " " => FilesContextCommand::QuickLook,
            Key::Function(2) if state.context_menu.target_paths.len() == 1 => FilesContextCommand::Rename,
            Key::Delete => FilesContextCommand::Delete { permanent: ev.mods.shift },
            _ => return false,
        }
    } else {
        return false;
    };
    if !state.context_menu.is_background {
        dispatch_item_command(state, pane, command);
    }
    true
}

fn handle_ctrl_shortcut(
    state: &mut NanoFilesState,
    ev: &KeyEvent,
    pane: usize,
    shift: bool,
    tx: &mut Tx,
) -> bool {
    let Some(ch) = shortcut_letter(ev) else {
        return super::search_highlight::handle_keyboard_nav_and_type_ahead(state, ev, pane);
    };
    match ch {
        'a' => {
            state.dispatch(FilesAction::Selection(FilesSelectionAction::SelectAll(pane)));
            true
        }
        'n' => {
            state.dispatch(FilesAction::Window(FilesWindowAction::NewWindow));
            true
        }
        't' => {
            state.dispatch(FilesAction::Tab(FilesTabAction::New(pane)));
            true
        }
        'w' => {
            close_active_tab_or_window(state, pane, tx);
            true
        }
        'l' => {
            let full_path = state
                .active_tab()
                .filter(|t| !t.is_home)
                .map(|t| t.path.clone())
                .unwrap_or_default();
            state.dismiss_popups();
            state.path_bar_editing = true;
            state.path_bar_edit = TextEdit::new(full_path);
            tx.focus("nanofiles-path-bar-input", true);
            true
        }
        'z' if shift => {
            state.dispatch(FilesAction::FileOp(FilesFileOpAction::Redo));
            true
        }
        'z' => {
            state.dispatch(FilesAction::FileOp(FilesFileOpAction::Undo));
            true
        }
        'y' => {
            state.dispatch(FilesAction::FileOp(FilesFileOpAction::Redo));
            true
        }
        'c' => {
            state.dispatch(FilesAction::FileOp(FilesFileOpAction::CopySelected(pane)));
            true
        }
        'x' => {
            state.dispatch(FilesAction::FileOp(FilesFileOpAction::CutSelected(pane)));
            true
        }
        'v' => {
            state.dispatch(FilesAction::FileOp(FilesFileOpAction::Paste(pane)));
            true
        }
        'r' if !shift => {
            state.dismiss_popups();
            state.dispatch(FilesAction::Nav(FilesNavAction::Refresh(pane)));
            true
        }
        'f' => {
            state.search_active = true;
            tx.focus("nanofiles-cmd-search-input", true);
            true
        }
        _ => super::search_highlight::handle_keyboard_nav_and_type_ahead(state, ev, pane),
    }
}

fn first_selected_entry(state: &NanoFilesState) -> Option<(String, bool)> {
    let tab = state.active_tab()?;
    let id = tab.selected_ids.first()?;
    tab.entries
        .iter()
        .find(|e| &e.id == id)
        .map(|e| (e.path.clone(), e.is_dir))
}
