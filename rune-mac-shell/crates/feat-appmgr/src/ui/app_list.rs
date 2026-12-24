//! Middle 286 DIP application list pane: search + multi-select toggle, single-row Filter & Sort
//! dropdown triggers (no flat filter chips!), compact health strip, scrollable app rows, and batch bar.

use std::collections::HashSet;
use std::sync::atomic::Ordering;

use macos_kit::controls::{ButtonRole, CheckState, MacButton, MacCheckbox};
use macos_kit::icons::MacIcon;
use macos_kit::tokens::ControlSize;
use macos_kit::{MacTextStyleExt, MacTheme, VirtualViewportSpec, compute_virtual_slice};
use rune::{
    Color, Cursor, Drag, El, Key, KeyEvent, Phase, ScrollPos, ScrollSpec, TextStyle, Tx, col, el,
    icon, row, spacer, text, text_input,
};
use shell_ui::colors::{FilesColors, MonitorPalette};

use super::i18n::{AppMgrStrings, app_mgr_strings};
use super::model::{
    APPMGR_LIST_MAX_WIDTH_DIP, APPMGR_LIST_MIN_WIDTH_DIP, APPMGR_LIST_WIDTH_DIP, AppEntry,
    AppFilter, AppMgrAction, AppMgrPopupMenu, format_mb,
};
use super::state::NanoAppManagerState;
use super::widgets::app_brand_badge;

/// Builds the resizable middle application list pane shown when `nav == AppMgrNav::Apps`.
pub fn build_app_list_pane(
    state: &NanoAppManagerState,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> El {
    let s = app_mgr_strings(state.locale);
    let filtered = state.filtered_apps();
    let total_mb: u64 = filtered.iter().map(|a| a.total_mb()).sum();
    let list_bg = if theme.dark { colors.content_bg } else { Color::WHITE };
    let list_w = state
        .list_width_dip
        .clamp(APPMGR_LIST_MIN_WIDTH_DIP, APPMGR_LIST_MAX_WIDTH_DIP);

    let mut pane = col()
        .key("appmgr-list-pane")
        .w(list_w)
        .h_full()
        .min_h(0.0)
        .fill(list_bg)
        .child(build_list_toolbar(state, filtered.len(), total_mb, list_bg, s, theme, colors, mon));

    if let Some(strip) = build_health_strip(state, s, theme, mon) {
        pane = pane.child(strip);
    }
    pane = pane.child(build_scrollable_list(state, &filtered, s, theme, colors, mon));
    if state.batch_mode {
        pane = pane.child(build_batch_bar(state, s, theme, colors, mon));
    }

    row()
        .key("appmgr-list-pane-wrap")
        .h_full()
        .min_h(0.0)
        .child(pane)
        .child(build_list_resize_divider(s, list_bg, theme, colors))
}

fn build_list_resize_divider(
    s: &AppMgrStrings,
    list_bg: Color,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    el().key("appmgr-list-divider")
        .role("separator")
        .label(s.resize_list_divider)
        .w(6.0)
        .h_full()
        .fill(list_bg)
        .hover(theme.accent_color().alpha(0.14))
        .center()
        .cursor(Cursor::ResizeColumn)
        .no_window_drag()
        .hit()
        .on_drag(|st: &mut NanoAppManagerState, d: &mut Drag, _| {
            if d.cancelled() {
                if let Some(start) = st.list_drag_start_w.take() {
                    st.list_width_dip =
                        start.clamp(APPMGR_LIST_MIN_WIDTH_DIP, APPMGR_LIST_MAX_WIDTH_DIP);
                }
                return;
            }
            match d.phase {
                Phase::Down => {
                    if d.clicks >= 2 {
                        st.list_width_dip = APPMGR_LIST_WIDTH_DIP;
                        st.list_drag_start_w = None;
                    } else {
                        st.list_drag_start_w = Some(st.list_width_dip);
                    }
                }
                Phase::Move => {
                    let start = *st.list_drag_start_w.get_or_insert(st.list_width_dip);
                    st.list_width_dip =
                        (start + d.dx).clamp(APPMGR_LIST_MIN_WIDTH_DIP, APPMGR_LIST_MAX_WIDTH_DIP);
                }
                Phase::Up => {
                    if let Some(start) = st.list_drag_start_w.take() {
                        st.list_width_dip = (start + d.dx)
                            .clamp(APPMGR_LIST_MIN_WIDTH_DIP, APPMGR_LIST_MAX_WIDTH_DIP);
                    }
                }
            }
        })
        .child(
            el().w(theme.hairline_dip())
                .h_full()
                .fill(colors.column_divider)
                .a11y_hidden(),
        )
}

#[allow(clippy::too_many_arguments)]
fn build_list_toolbar(
    state: &NanoAppManagerState,
    visible_count: usize,
    total_mb: u64,
    list_bg: Color,
    s: &AppMgrStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> El {
    let summary = format!(
        "{visible_count} {} · {} {}",
        s.list_count_unit,
        s.list_total_prefix,
        format_mb(total_mb)
    );
    col()
        .key("appmgr-list-toolbar")
        .w_full()
        .px(10.0)
        .pt(10.0)
        .pb(8.0)
        .gap(7.0)
        .fill(list_bg)
        .child(build_search_and_batch_row(state, s, theme, colors, mon))
        .child(build_filter_sort_row(state, s, theme, colors, mon))
        .child(text(summary).font(TextStyle::new(11.0, 500.0).tabular_nums()).color(theme.palette().label_secondary).px(2.0))
        .child(el().w_full().h(theme.hairline_dip()).fill(colors.hairline).a11y_hidden())
}

fn build_search_and_batch_row(
    state: &NanoAppManagerState,
    s: &AppMgrStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> El {
    let p = theme.palette();
    let mut search_box = row()
        .key("appmgr-search-box")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h(28.0)
        .px(8.0)
        .gap(6.0)
        .radius(8.0)
        .continuous_corners()
        .center_y()
        .fill(colors.input_well_bg)
        .border(theme.hairline_dip(), colors.input_well_border)
        .child(icon(&MacIcon::SEARCH, 12.5).color(p.label_tertiary).a11y_hidden())
        .child(
            text_input(&state.search, TextStyle::new(12.0, 450.0))
                .key("appmgr-search-input")
                .label(s.search_placeholder)
                .single_line()
                .grow(1.0)
                .shrink()
                .color(p.label_primary)
                .placeholder(s.search_placeholder, p.label_tertiary)
                .on_edit(|st: &mut NanoAppManagerState| &mut st.search)
                .on_input_change(|st: &mut NanoAppManagerState, _| {
                    let q = st.search.text.clone();
                    st.emit(AppMgrAction::SetSearchQuery(q));
                })
                .on_key(|st: &mut NanoAppManagerState, ev: &KeyEvent, tx: &mut Tx| {
                    if ev.key == Key::Escape {
                        st.search = rune::TextEdit::default();
                        st.emit(AppMgrAction::SetSearchQuery(String::new()));
                        tx.focus("appmgr-root", false);
                        true
                    } else {
                        false
                    }
                }),
        );

    if !state.search.text.is_empty() {
        search_box = search_box.child(
            el().key("appmgr-search-clear")
                .role("button")
                .label(s.clear_search)
                .size(16.0, 16.0)
                .center()
                .hit()
                .on_press(|st: &mut NanoAppManagerState| {
                    st.search = rune::TextEdit::default();
                    st.emit(AppMgrAction::SetSearchQuery(String::new()));
                })
                .child(icon(&MacIcon::XMARK_CIRCLE_FILL, 12.0).color(p.label_tertiary).a11y_hidden()),
        );
    }

    let on = state.batch_mode;
    let batch_btn = el()
        .key("appmgr-batch-toggle")
        .role("button")
        .label(s.batch_select_tooltip)
        .help(s.batch_select_tooltip)
        .size(28.0, 28.0)
        .radius(8.0)
        .continuous_corners()
        .center()
        .fill(if on { mon.chip_active_bg } else { colors.path_bar_bg })
        .border(theme.hairline_dip(), if on { mon.chip_active_border } else { colors.path_bar_border })
        .hover(if on { mon.chip_active_bg } else { colors.path_bar_hover_bg })
        .hit()
        .on_press(|st: &mut NanoAppManagerState| {
            st.batch_mode = !st.batch_mode;
            st.emit(AppMgrAction::ToggleBatchMode(st.batch_mode));
        })
        .child(icon(&MacIcon::CHECKMARK_CIRCLE, 13.5).color(if on { mon.chip_active_fg } else { p.label_secondary }).a11y_hidden());

    row().key("appmgr-search-row").w_full().gap(6.0).center_y().child(search_box).child(batch_btn)
}

fn build_filter_sort_row(
    state: &NanoAppManagerState,
    s: &AppMgrStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> El {
    let p = theme.palette();
    let filtered = state.app_filter != AppFilter::All;
    let filter_open = state.open_menu == Some(AppMgrPopupMenu::Filter);
    let sort_open = state.open_menu == Some(AppMgrPopupMenu::Sort);

    let filter_lbl = format!("{}: {}", s.filter_prefix, s.filter_short_label(state.app_filter));
    let (f_bg, f_fg, f_bd) = if filtered || filter_open {
        (mon.chip_active_bg, mon.chip_active_fg, mon.chip_active_border)
    } else {
        (colors.path_bar_bg, p.label_primary, colors.path_bar_border)
    };

    let filter_trigger = row()
        .key("appmgr-filter-trigger")
        .role("button")
        .label(&filter_lbl)
        .h(25.0)
        .px(8.0)
        .gap(5.0)
        .radius(7.0)
        .continuous_corners()
        .center_y()
        .fill(f_bg)
        .border(theme.hairline_dip(), f_bd)
        .hover(if filtered { f_bg } else { colors.path_bar_hover_bg })
        .hit()
        .on_press(|st: &mut NanoAppManagerState| {
            st.open_menu = (st.open_menu != Some(AppMgrPopupMenu::Filter)).then_some(AppMgrPopupMenu::Filter);
        })
        .child(icon(&MacIcon::FILTER_FUNNEL, 11.5).color(f_fg).a11y_hidden())
        .child(text(filter_lbl).font(TextStyle::new(11.0, 560.0)).color(f_fg))
        .child(icon(&MacIcon::CHEVRON_DOWN, 9.5).color(f_fg).a11y_hidden());

    let sort_lbl = s.sort_label(state.sort_mode);
    let sort_trigger = row()
        .key("appmgr-sort-trigger")
        .role("button")
        .label(sort_lbl)
        .h(25.0)
        .px(7.0)
        .gap(4.0)
        .radius(7.0)
        .continuous_corners()
        .center_y()
        .fill(if sort_open { colors.path_bar_hover_bg } else { Color::TRANSPARENT })
        .hover(colors.row_hover_bg)
        .hit()
        .on_press(|st: &mut NanoAppManagerState| {
            st.open_menu = (st.open_menu != Some(AppMgrPopupMenu::Sort)).then_some(AppMgrPopupMenu::Sort);
        })
        .child(text(sort_lbl).font(TextStyle::new(11.0, 560.0)).color(p.label_secondary))
        .child(icon(&MacIcon::CHEVRON_DOWN, 9.5).color(p.label_tertiary).a11y_hidden());

    row().key("appmgr-filter-sort-row").w_full().gap(6.0).center_y().child(filter_trigger).child(spacer()).child(sort_trigger)
}

fn build_health_strip(
    state: &NanoAppManagerState,
    s: &AppMgrStrings,
    theme: &MacTheme,
    mon: &MonitorPalette,
) -> Option<El> {
    let total_cache = state.total_reclaimable_cache_mb();
    let broken = state.broken_app_count();
    if total_cache < 200 && broken == 0 {
        return None;
    }
    let mut summary = format!("{} {} {}", s.health_reclaim_prefix, format_mb(total_cache), s.health_cache_word);
    if broken > 0 {
        summary.push_str(&format!(" · {broken} {}", s.health_broken_suffix));
    }

    Some(
        row().key("appmgr-health-strip").w_full().px(8.0).pt(7.0).pb(2.0).child(
            row()
                .w_full()
                .px(10.0)
                .py(7.0)
                .gap(6.0)
                .radius(9.0)
                .continuous_corners()
                .center_y()
                .fill(mon.suspended_bg)
                .border(theme.hairline_dip(), mon.takeover_warn_border)
                .child(text(summary).font(TextStyle::new(11.0, 580.0).tabular_nums()).color(mon.suspended_amber).truncate().grow(1.0).shrink())
                .child(
                    el().key("appmgr-health-clean-all")
                        .role("button")
                        .label(s.clean_all_now)
                        .px(4.0)
                        .py(2.0)
                        .radius(5.0)
                        .hover(mon.neutral_hover)
                        .hit()
                        .on_press(|st: &mut NanoAppManagerState| st.clean_all_caches())
                        .child(text(s.clean_all_now).font(TextStyle::new(11.0, 680.0)).color(mon.suspended_amber)),
                ),
        ),
    )
}

const APPMGR_ROW_HEIGHT_DIP: f32 = 48.0;
const APPMGR_ROW_GAP_DIP: f32 = 2.0;
const APPMGR_ROW_STRIDE_DIP: f32 = APPMGR_ROW_HEIGHT_DIP + APPMGR_ROW_GAP_DIP;

fn build_scrollable_list(
    state: &NanoAppManagerState,
    filtered: &[&AppEntry],
    s: &AppMgrStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> El {
    let selected_id = state.selected_app().map(|a| a.id.as_str()).unwrap_or("");
    let total_rows = filtered.len();
    let mut list = col()
        .key("appmgr-app-list-items")
        .w_full()
        .px(6.0)
        .py(6.0)
        .gap(APPMGR_ROW_GAP_DIP);

    if filtered.is_empty() {
        list = list.child(row().w_full().py(36.0).center().child(
            text(s.list_empty).font(TextStyle::new(12.0, 480.0)).color(theme.palette().label_secondary),
        ));
        return col()
            .key("appmgr-app-list-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(list);
    }

    const APPMGR_PRELOAD_OVERSCAN_ROWS: usize = 24;
    let measured_vh = f32::from_bits(state.list_viewport_h_bits.load(Ordering::Relaxed));
    let viewport_h = if measured_vh > 40.0 { measured_vh } else { 520.0 };
    let slice = compute_virtual_slice(
        VirtualViewportSpec::new(
            total_rows,
            APPMGR_ROW_STRIDE_DIP,
            state.list_scroll_offset,
            viewport_h,
        )
        .with_overscan(APPMGR_PRELOAD_OVERSCAN_ROWS),
    );
    let batch_selected: HashSet<&str> = if state.batch_mode {
        state.batch_selected_ids.iter().map(String::as_str).collect()
    } else {
        HashSet::new()
    };

    if slice.start > 0 {
        let top_h = (slice.top_spacer_height - APPMGR_ROW_GAP_DIP).max(0.0);
        if top_h > 0.0 {
            list = list.child(el().key("appmgr-vtop").w_full().h(top_h).a11y_hidden());
        }
    }
    for app in &filtered[slice.range()] {
        let checked = state.batch_mode && batch_selected.contains(app.id.as_str());
        list = list.child(build_app_row(
            state,
            app,
            app.id == selected_id,
            checked,
            s,
            theme,
            colors,
            mon,
        ));
    }
    if slice.end < total_rows {
        let bot_h = (slice.bottom_spacer_height - APPMGR_ROW_GAP_DIP).max(0.0);
        if bot_h > 0.0 {
            list = list.child(el().key("appmgr-vbot").w_full().h(bot_h).a11y_hidden());
        }
    }

    let rendered_win = (slice.start, slice.end);
    let scroll_bits = state.list_scroll_y_bits.clone();
    let vh_bits = state.list_viewport_h_bits.clone();

    col()
        .key("appmgr-app-list-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .on_scroll_offset(move |pos: ScrollPos| {
            scroll_bits.store(pos.offset[1].max(0.0).to_bits(), Ordering::Relaxed);
            if pos.viewport[1] > 40.0 {
                vh_bits.store(pos.viewport[1].to_bits(), Ordering::Relaxed);
            }
        })
        .child(list.on_layout_tx(move |st: &mut NanoAppManagerState, _rect, tx: &mut Tx| {
            let live_y = f32::from_bits(st.list_scroll_y_bits.load(Ordering::Relaxed)).max(0.0);
            let live_vh = f32::from_bits(st.list_viewport_h_bits.load(Ordering::Relaxed));
            let eff_vh = if live_vh > 40.0 { live_vh } else { viewport_h };
            let next = compute_virtual_slice(
                VirtualViewportSpec::new(total_rows, APPMGR_ROW_STRIDE_DIP, live_y, eff_vh)
                    .with_overscan(APPMGR_PRELOAD_OVERSCAN_ROWS),
            );
            let changed = (next.start, next.end) != rendered_win;
            st.list_scroll_offset = live_y;
            if !changed {
                tx.live_only();
            }
        }))
}

#[allow(clippy::too_many_arguments)]
fn build_app_row(
    state: &NanoAppManagerState,
    app: &AppEntry,
    selected: bool,
    batch_checked: bool,
    s: &AppMgrStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> El {
    let p = theme.palette();
    let app_id = app.id.clone();
    let (dot_color, subtitle) = resolve_row_status(app, selected, s, mon);
    let bg = if selected { colors.row_selected_bg } else { Color::TRANSPARENT };
    let name_fg = if selected { Color::WHITE } else { p.label_primary };
    let sub_fg = if selected { Color::WHITE.alpha(0.86) } else { p.label_secondary };

    let mut top = row().w_full().gap(6.0).center_y().child(
        text(&app.name).font(TextStyle::new(12.5, 600.0)).color(name_fg).truncate().grow(1.0).shrink(),
    );
    if let Some(dc) = dot_color {
        top = top.child(el().size(6.0, 6.0).radius(3.0).fill(dc).a11y_hidden());
    }

    let mut row_el = row()
        .key(format!("appmgr-app-row-{}", app.id))
        .role("button")
        .label(&app.name)
        .w_full()
        .px(9.0)
        .py(8.0)
        .gap(9.0)
        .radius(10.0)
        .continuous_corners()
        .center_y()
        .fill(bg)
        .hover(if selected { bg } else { colors.row_hover_bg })
        .hit()
        .on_press(move |st: &mut NanoAppManagerState| {
            st.dismiss_menus();
            st.selected_app_id = app_id.clone();
            st.emit(AppMgrAction::SelectApp(app_id.clone()));
        });

    if state.batch_mode {
        let chk_id = app.id.clone();
        row_el = row_el.child(
            MacCheckbox::new(if batch_checked { CheckState::Checked } else { CheckState::Unchecked })
                .key(format!("appmgr-batch-chk-{}", app.id))
                .size(ControlSize::Small)
                .on_toggle(move |st: &mut NanoAppManagerState| st.toggle_batch_selected(&chk_id))
                .build(theme),
        );
    }

    row_el
        .child(app_brand_badge(app, false, theme))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(top)
                .child(text(subtitle).font(TextStyle::new(11.0, 460.0).tabular_nums()).color(sub_fg).truncate()),
        )
}

fn resolve_row_status(
    app: &AppEntry,
    selected: bool,
    s: &AppMgrStrings,
    mon: &MonitorPalette,
) -> (Option<Color>, String) {
    let base = format_mb(app.total_mb());
    let run_dot = if selected { Color::WHITE.alpha(0.92) } else { mon.eco_qos_green };
    if app.broken {
        (Some(mon.suspended_amber), s.status_broken_short.to_owned())
    } else if app.has_live_privacy() {
        (Some(mon.high_load_red), format!("{base} · {}", s.status_live_cam))
    } else if app.firewall_blocked {
        (Some(mon.high_load_red), format!("{base} · {}", s.status_blocked_short))
    } else if app.cache_mb >= 1024 {
        (app.is_running().then_some(run_dot), format!("{base} · {} {}", s.status_cache_prefix, format_mb(app.cache_mb)))
    } else if app.is_running() {
        (Some(run_dot), format!("{base} · {}", s.status_running))
    } else {
        (None, base)
    }
}

fn build_batch_bar(
    state: &NanoAppManagerState,
    s: &AppMgrStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> El {
    let count = state.batch_selected_ids.len();
    let label = format!("{} {count} {}", s.batch_selected_prefix, s.batch_selected_suffix);
    col()
        .key("appmgr-batch-bar")
        .w_full()
        .child(el().w_full().h(theme.hairline_dip()).fill(colors.hairline).a11y_hidden())
        .child(
            row()
                .w_full()
                .px(10.0)
                .py(8.0)
                .gap(6.0)
                .center_y()
                .fill(mon.chip_active_bg)
                .child(text(label).font(TextStyle::new(11.5, 620.0).tabular_nums()).color(mon.chip_active_fg))
                .child(spacer())
                .child(
                    MacButton::new(s.clean_cache)
                        .key("appmgr-batch-clean")
                        .size(ControlSize::Small)
                        .disabled(count == 0)
                        .on_press(|st: &mut NanoAppManagerState| {
                            let ids = st.batch_selected_ids.clone();
                            for id in &ids { st.clean_app_cache(id); }
                            st.emit(AppMgrAction::BatchCleanCaches(ids));
                        })
                        .build(theme),
                )
                .child(
                    MacButton::new(s.batch_uninstall)
                        .key("appmgr-batch-uninstall")
                        .size(ControlSize::Small)
                        .role(ButtonRole::ProminentDestructive)
                        .disabled(count == 0)
                        .on_press(|st: &mut NanoAppManagerState| {
                            let ids = st.batch_selected_ids.clone();
                            st.emit(AppMgrAction::BatchUninstall(ids));
                        })
                        .build(theme),
                ),
        )
}
