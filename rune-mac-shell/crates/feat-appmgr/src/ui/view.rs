//! Top-level declarative Liquid Glass window view for NanoAppManager (`app_manager_view`),
//! including the 36pt titlebar and `DualPlaneOverlayHost` dropdown menus & modal sheets.

use macos_kit::MacTheme;
use macos_kit::icons::MacIcon;
use macos_kit::overlay_host::DualPlaneOverlayHost;
use macos_kit::overlays::{MacMenu, MacMenuItem};
use macos_kit::tokens::sizes::WINDOW_CORNER_RADIUS_DIP;
use rune::{
    Color, Cx, El, Key, KeyEvent, Shadow, Side, Spring, TextStyle, Transition, Tx, col, el, icon,
    row,
};
use shell_ui::colors::{FilesColors, files_colors, monitor_palette};
use shell_ui::win_controls::{WinControlsStyle, build_caption_controls};

use super::app_list::build_app_list_pane;
use super::detail_overview::build_app_detail_pane;
use super::i18n::{AppMgrStrings, app_mgr_strings};
use super::model::{
    APPMGR_LIST_MAX_WIDTH_DIP, APPMGR_LIST_MIN_WIDTH_DIP, APPMGR_SIDEBAR_WIDTH_DIP,
    APPMGR_TITLEBAR_HEIGHT_DIP, AppFilter, AppMgrAction, AppMgrNav, AppMgrPopupMenu,
    AppMgrWindowControl, AppSortMode,
};
use super::pages::{build_privacy_page, build_startup_page};
use super::pages_recovery::{build_quarantine_page, build_settings_page};
use super::sheets::build_sheet_overlay;
use super::sidebar::build_sidebar;
use super::state::{NanoAppManagerState, handle_app_manager_key_shortcut};

const FILTER_MENU_WIDTH_DIP: f32 = 188.0;
const SORT_MENU_WIDTH_DIP: f32 = 164.0;
const MENU_EDGE_MARGIN_DIP: f32 = 10.0;
const MENU_ANCHOR_Y_DIP: f32 = APPMGR_TITLEBAR_HEIGHT_DIP + 74.0;

/// Builds the complete declarative macOS Tahoe / Liquid Glass UI tree for NanoAppManager.
pub fn app_manager_view(
    state: &NanoAppManagerState,
    cx: &mut Cx<NanoAppManagerState>,
) -> El {
    cx.zoom(shell_ui::tokens::shell_scale() as f32);
    let (win_w, win_h) = cx.window_size();
    let theme = MacTheme {
        dark: state.dark,
        dpi_scale: cx.env().scale,
        reduce_transparency: state.reduce_transparency,
        reduce_motion: state.reduce_motion,
        ..Default::default()
    };

    configure_help_look(cx, &theme);
    let colors = files_colors(state.dark, state.reduce_transparency);
    let mon = monitor_palette(state.dark, state.reduce_transparency);

    let sidebar = build_sidebar(state, &theme, &colors, &mon);
    let titlebar = build_titlebar(state, &theme, &colors);
    let right_body = match state.nav {
        AppMgrNav::Apps => row()
            .key("appmgr-apps-split")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(build_app_list_pane(state, &theme, &colors, &mon))
            .child(build_app_detail_pane(state, &theme, &colors, &mon)),
        AppMgrNav::Startup => build_startup_page(state, &theme, &colors, &mon),
        AppMgrNav::Privacy => build_privacy_page(state, &theme, &colors, &mon),
        AppMgrNav::Quarantine => build_quarantine_page(state, &theme, &colors, &mon),
        AppMgrNav::Settings => build_settings_page(state, &theme, &colors, &mon),
    };

    let right_col = col()
        .key("appmgr-right-col")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .min_h(0.0)
        .fill(colors.content_bg)
        .child(titlebar)
        .child(right_body);

    let split_row = row()
        .key("appmgr-window-clip")
        .w_full()
        .h_full()
        .radius(WINDOW_CORNER_RADIUS_DIP)
        .continuous_corners()
        .clip_rounded(WINDOW_CORNER_RADIUS_DIP)
        .fill(colors.content_bg)
        .child(sidebar)
        .child(right_col);

    let shell = el()
        .key("appmgr-window")
        .w_full()
        .h_full()
        .radius(WINDOW_CORNER_RADIUS_DIP)
        .continuous_corners()
        .fill(colors.content_bg)
        .child(split_row);

    let mut overlays = DualPlaneOverlayHost::new(APPMGR_TITLEBAR_HEIGHT_DIP);
    if let Some(sheet) = build_sheet_overlay(state, &theme, &colors, &mon) {
        overlays.push_dialog_modal(sheet);
    }
    if let Some(menu) = build_popup_menu_overlay(state, win_w, win_h, &theme) {
        overlays.push_topmost(menu);
    }

    shell_ui::settings_window::window_frame(shell, overlays.build_layers(), &theme)
        .key("appmgr-root")
        .focusable(true)
        .no_focus_ring()
        .on_mount(|_st: &mut NanoAppManagerState, tx: &mut Tx| {
            tx.focus("appmgr-root", false);
        })
        .on_key_preview(on_app_manager_key_preview)
}

fn configure_help_look(cx: &mut Cx<NanoAppManagerState>, theme: &MacTheme) {
    let ink = if theme.dark { Color::WHITE } else { Color::BLACK };
    cx.help_look(
        rune::HelpLook::system(theme.dark)
            .fill(theme.window_bg())
            .ink(theme.palette().label_primary)
            .font(TextStyle::new(11.5, 510.0))
            .padding(8.0, 4.0)
            .ring(theme.hairline_dip(), ink.alpha(0.18))
            .radius(6.0)
            .side(Side::Bottom)
            .arrow(0.0)
            .gap(5.0)
            .delay(0.55)
            .skip_delay(0.4)
            .shadows([Shadow::core_animation(
                0.0,
                2.0,
                5.0,
                Color::BLACK.alpha(0.14),
            )]),
    );
}

fn build_titlebar(
    state: &NanoAppManagerState,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let s = app_mgr_strings(state.locale);
    let win_ctrls = build_caption_controls(
        "appmgr",
        WinControlsStyle {
            locale: state.locale,
            dark: state.dark,
            reduce_transparency: state.reduce_transparency,
            window_active: state.window_active,
        },
        |st: &mut NanoAppManagerState, tx: &mut Tx| {
            st.emit_window_control(AppMgrWindowControl::Minimize);
            tx.minimize();
        },
        |st: &mut NanoAppManagerState, tx: &mut Tx| {
            st.emit_window_control(AppMgrWindowControl::ToggleMaximize);
            tx.toggle_maximized();
        },
        |st: &mut NanoAppManagerState, tx: &mut Tx| {
            st.emit_window_control(AppMgrWindowControl::Close);
            tx.close_window();
        },
    );

    let refresh_btn = el()
        .key("appmgr-tb-refresh")
        .role("button")
        .label(s.refresh_tooltip)
        .help(s.refresh_tooltip)
        .size(26.0, 26.0)
        .radius(7.0)
        .center()
        .hover(colors.row_hover_bg)
        .no_window_drag()
        .hit()
        .on_press(|st: &mut NanoAppManagerState| {
            st.dismiss_menus();
            st.emit(AppMgrAction::RefreshInventory);
        })
        .child(
            icon(&MacIcon::REFRESH, 13.0)
                .color(theme.palette().label_secondary)
                .a11y_hidden(),
        );

    col()
        .key("appmgr-titlebar-wrap")
        .w_full()
        .child(
            row()
                .key("appmgr-titlebar")
                .w_full()
                .h(APPMGR_TITLEBAR_HEIGHT_DIP)
                .pl(12.0)
                .gap(6.0)
                .center_y()
                .fill(colors.content_bg)
                .window_drag()
                .child(
                    el().key("appmgr-titlebar-drag")
                        .grow(1.0)
                        .h_full()
                        .window_drag()
                        .a11y_hidden(),
                )
                .child(refresh_btn)
                .child(win_ctrls),
        )
        .child(el().w_full().h(theme.hairline_dip()).fill(colors.hairline).a11y_hidden())
}

/// Builds the floating `MacMenu` overlay for the 5-item Filter dropdown or 3-item Sort dropdown.
pub fn build_popup_menu_overlay(
    state: &NanoAppManagerState,
    win_w: f32,
    win_h: f32,
    theme: &MacTheme,
) -> Option<El> {
    let which = state.open_menu?;
    if state.nav != AppMgrNav::Apps {
        return None;
    }
    let s = app_mgr_strings(state.locale);
    let list_w = state
        .list_width_dip
        .clamp(APPMGR_LIST_MIN_WIDTH_DIP, APPMGR_LIST_MAX_WIDTH_DIP);
    let (menu, width, raw_x) = match which {
        AppMgrPopupMenu::Filter => (
            build_filter_menu(state, s),
            FILTER_MENU_WIDTH_DIP,
            APPMGR_SIDEBAR_WIDTH_DIP + 10.0,
        ),
        AppMgrPopupMenu::Sort => (
            build_sort_menu(state, s),
            SORT_MENU_WIDTH_DIP,
            APPMGR_SIDEBAR_WIDTH_DIP + list_w - SORT_MENU_WIDTH_DIP - 10.0,
        ),
    };

    let max_x = (win_w - width - MENU_EDGE_MARGIN_DIP).max(MENU_EDGE_MARGIN_DIP);
    let x = raw_x.clamp(MENU_EDGE_MARGIN_DIP, max_x);
    let y = MENU_ANCHOR_Y_DIP;
    let max_h = (win_h - y - MENU_EDGE_MARGIN_DIP).max(120.0);

    let panel = menu
        .width(width)
        .min_width(width)
        .max_width(width)
        .max_height(max_h)
        .no_shadow_margin()
        .liquid_glass(true)
        .animated(false)
        .build(theme);

    Some(
        el().key("appmgr-popup-menu-backdrop")
            .w_full()
            .h_full()
            .transition(Transition::none())
            .motion(Spring::NONE)
            .instant_changes()
            .on_background_press(|st: &mut NanoAppManagerState| st.open_menu = None)
            .child(
                el().absolute(x, y)
                    .transition(Transition::none())
                    .motion(Spring::NONE)
                    .child(panel),
            ),
    )
}

fn build_filter_menu(state: &NanoAppManagerState, s: &AppMgrStrings) -> MacMenu {
    let mut menu = MacMenu::new()
        .key("appmgr-filter-menu")
        .item_key_prefix("appmgr-flt")
        .reserve_check_gutter(true);
    for filter in AppFilter::ALL {
        let count = state.filter_count(filter);
        let item_id = format!("{filter:?}");
        menu = menu.item(
            MacMenuItem::new(item_id, s.filter_label(filter))
                .checked(state.app_filter == filter)
                .shortcut(count.to_string())
                .on_select(move |st: &mut NanoAppManagerState| {
                    st.app_filter = filter;
                    st.open_menu = None;
                    st.emit(AppMgrAction::SetAppFilter(filter));
                }),
        );
    }
    menu
}

fn build_sort_menu(state: &NanoAppManagerState, s: &AppMgrStrings) -> MacMenu {
    let mut menu = MacMenu::new()
        .key("appmgr-sort-menu")
        .item_key_prefix("appmgr-srt")
        .reserve_check_gutter(true);
    for sort in AppSortMode::ALL {
        let item_id = format!("{sort:?}");
        menu = menu.item(
            MacMenuItem::new(item_id, s.sort_label(sort))
                .checked(state.sort_mode == sort)
                .on_select(move |st: &mut NanoAppManagerState| {
                    st.sort_mode = sort;
                    st.open_menu = None;
                    st.emit(AppMgrAction::SetSortMode(sort));
                }),
        );
    }
    menu
}

fn on_app_manager_key_preview(
    state: &mut NanoAppManagerState,
    ev: &KeyEvent,
    tx: &mut Tx,
) -> bool {
    if ev.key != Key::Escape && tx.text_focused() {
        return false;
    }
    let handled = handle_app_manager_key_shortcut(state, &ev.key, ev.mods);
    if state.search_focus_requested {
        state.search_focus_requested = false;
        tx.focus("appmgr-search-input", true);
    }
    handled
}
