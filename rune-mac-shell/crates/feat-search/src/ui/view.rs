//! Top-level declarative Liquid Glass window view and keyboard shortcut router for NanoSearch.

use macos_kit::MacTheme;
use macos_kit::chrome::{MacToolbar, MacWindowChrome, WindowChromeConfig};
use macos_kit::overlay_host::DualPlaneOverlayHost;
use rune::{Cx, El, Key, KeyEvent, Tx, col, row};

use shell_ui::colors::search_colors;

use super::context_menu::build_context_menu_overlay;
use super::filter_chips::build_filter_chips_bar;
use super::inspector::build_inspector_pane;
use super::model::{
    NANOSEARCH_FILTER_BAR_HEIGHT_DIP, NANOSEARCH_STATUS_BAR_HEIGHT_DIP,
    NANOSEARCH_TOP_BAR_HEIGHT_DIP, NanoSearchCallbacks,
};
use super::quicklook::build_quicklook_overlay;
use super::result_table::{RESULT_SCROLL_KEY, build_result_table};
use super::search_bar::{
    SEARCH_INPUT_KEY, build_leading_toolbar, build_search_capsule, build_window_caption_controls,
};
use super::state::NanoSearchState;
use super::status_bar::build_status_bar;
use super::syntax_popover::build_syntax_popover_overlay;

/// Stable Rune element key for the NanoSearch root container (keyboard focus target for result
/// list navigation and Quick Look shortcuts).
pub(crate) const SEARCH_ROOT_KEY: &str = "nanosearch-root";

/// Builds the complete declarative Liquid Glass Rune UI tree for a standalone NanoSearch window
/// using `state.callbacks`.
///
/// Compatible directly with `rune::Runtime::new(state, nanosearch_view, ...)` and `WindowSpec`.
pub fn nanosearch_view(state: &NanoSearchState, cx: &mut Cx<NanoSearchState>) -> El {
    nanosearch_view_with_callbacks(cx, state, &state.callbacks)
}

/// Builds the complete declarative Liquid Glass Rune UI tree for NanoSearch with an explicit
/// [`NanoSearchCallbacks`] bundle.
pub fn nanosearch_view_with_callbacks(
    cx: &mut Cx<NanoSearchState>,
    state: &NanoSearchState,
    callbacks: &NanoSearchCallbacks,
) -> El {
    cx.zoom(shell_ui::tokens::shell_scale() as f32);
    let (win_w, win_h) = cx.window_size();
    let dpi_scale = if state.dpi_scale > 0.25 {
        state.dpi_scale
    } else {
        cx.env().scale
    };
    let theme = MacTheme {
        dark: state.dark,
        dpi_scale,
        reduce_transparency: state.reduce_transparency,
        ..Default::default()
    };
    configure_tooltip_look(cx, &theme);

    let colors = search_colors(state.dark, state.reduce_transparency);
    let header_h = WindowChromeConfig::UnifiedToolbar.total_header_height_dip(false);
    let workspace_h = (win_h
        - header_h
        - NANOSEARCH_FILTER_BAR_HEIGHT_DIP
        - NANOSEARCH_STATUS_BAR_HEIGHT_DIP)
        .max(120.0);

    let mut workspace = row()
        .key("nanosearch-workspace")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(build_result_table(
            state,
            callbacks,
            workspace_h,
            &theme,
            &colors,
        ));

    if let Some(inspector) = build_inspector_pane(state, callbacks, &theme, &colors) {
        workspace = workspace.child(inspector);
    }

    let body = col()
        .key("nanosearch-body")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(colors.window_bg)
        .child(build_filter_chips_bar(state, callbacks, &theme, &colors))
        .child(workspace)
        .child(build_status_bar(state, callbacks, &theme, &colors));

    let chrome = MacWindowChrome::new(WindowChromeConfig::UnifiedToolbar)
        .key("nanosearch-window")
        .size(win_w, win_h)
        .window_active(state.active)
        .show_title(false)
        .hide_traffic_lights(true)
        .shadow_headroom(Some(0.0))
        .toolbar(
            MacToolbar::new()
                .height(NANOSEARCH_TOP_BAR_HEIGHT_DIP)
                .trailing_inset(shell_ui::win_controls::WIN_CTRL_GROUP_W_DIP),
        )
        .toolbar_leading(build_leading_toolbar(state, callbacks, &theme))
        .toolbar_center(build_search_capsule(state, callbacks, win_w, &theme, &colors))
        .content(body)
        .build(&theme);

    let win_controls = shell_ui::win_controls::pin_top_right_controls(
        "nanosearch-win-controls-top-right",
        build_window_caption_controls(state, callbacks),
    );

    let mut overlays = DualPlaneOverlayHost::new(header_h);
    if let Some(ql) = build_quicklook_overlay(state, callbacks, win_w, win_h, &theme, &colors) {
        overlays.push_dialog_modal(ql);
    }
    if let Some(popover) =
        build_syntax_popover_overlay(state, callbacks, win_w, win_h, &theme, &colors)
    {
        overlays.push_topmost(popover);
    }
    if let Some(ctx_menu) = build_context_menu_overlay(state, callbacks, win_w, win_h, &theme) {
        overlays.push_topmost(ctx_menu);
    }

    let s = super::strings::search_strings(state.locale);
    shell_ui::settings_window::window_frame_with_controls(
        chrome,
        win_controls,
        overlays.build_layers(),
        &theme,
    )
        .key(SEARCH_ROOT_KEY)
        .label(s.app_title)
        .focusable(true)
        .no_focus_ring()
        .on_mount(|_st: &mut NanoSearchState, tx: &mut Tx| {
            tx.focus(SEARCH_INPUT_KEY, false);
        })
        .on_key_preview(handle_search_key_preview)
}

fn configure_tooltip_look(cx: &mut Cx<NanoSearchState>, theme: &MacTheme) {
    let ink = if theme.dark {
        rune::Color::WHITE
    } else {
        rune::Color::BLACK
    };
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
            .delay(0.50)
            .skip_delay(0.35)
            .shadows([rune::Shadow::core_animation(
                0.0,
                2.0,
                5.0,
                rune::Color::BLACK.alpha(0.14),
            )]),
    );
}

/// Global keyboard shortcut handler for NanoSearch (`Up`/`Down`, `Enter`/`Ctrl+Enter`, `Space`,
/// `Alt+1..8`, `Esc`, `Ctrl+F`/`Ctrl+L`, `Ctrl+Shift+C`, `Del`).
pub fn handle_search_key_preview(
    state: &mut NanoSearchState,
    ev: &KeyEvent,
    tx: &mut Tx,
) -> bool {
    if ev.key == Key::Escape {
        return handle_escape_key(state, tx);
    }

    let ctrl = ev.mods.ctrl || ev.mods.cmd;
    let alt = ev.mods.alt;
    let shift = ev.mods.shift;

    if alt
        && !ctrl
        && let Some(slot) = parse_digit_hotkey(&ev.key)
        && let Some(cat) = state.select_category_by_hotkey(slot)
    {
        state.dismiss_popups();
        if let Some(cb) = state.callbacks.on_category_change.clone() {
            cb(cat);
        }
        return true;
    }

    if ctrl {
        return handle_ctrl_key(state, ev, shift, tx);
    }

    match &ev.key {
        Key::Down => {
            if let Some(idx) = state.select_next() {
                tx.focus(SEARCH_ROOT_KEY, false);
                tx.scroll_into_view_in(RESULT_SCROLL_KEY, format!("nanosearch-row-{idx}"));
                if let Some(cb) = state.callbacks.on_select_row.clone() {
                    cb(idx);
                }
            }
            true
        }
        Key::Up => {
            if let Some(idx) = state.select_prev() {
                tx.focus(SEARCH_ROOT_KEY, false);
                tx.scroll_into_view_in(RESULT_SCROLL_KEY, format!("nanosearch-row-{idx}"));
                if let Some(cb) = state.callbacks.on_select_row.clone() {
                    cb(idx);
                }
            }
            true
        }
        Key::Text(ch) if ch == " " && !alt => {
            if state.quicklook_open {
                state.quicklook_open = false;
                tx.focus(SEARCH_ROOT_KEY, false);
                if let Some(cb) = state.callbacks.on_quicklook_toggle.clone() {
                    cb(false);
                }
                return true;
            }
            if (!tx.text_focused() || state.query.is_empty()) && state.selected_row().is_some() {
                state.context_menu_open = false;
                state.syntax_popover_open = false;
                state.quicklook_open = true;
                tx.focus(SEARCH_ROOT_KEY, false);
                if let Some(cb) = state.callbacks.on_quicklook_toggle.clone() {
                    cb(true);
                }
                return true;
            }
            false
        }
        Key::Enter if !tx.text_focused() => {
            if let Some(idx) = state.selected_index
                && let Some(cb) = state.callbacks.on_open_row.clone()
            {
                cb(idx);
                return true;
            }
            false
        }
        Key::Delete if !tx.text_focused() => {
            if let Some(idx) = state.selected_index
                && let Some(cb) = state.callbacks.on_trash_row.clone()
            {
                cb(idx);
                return true;
            }
            false
        }
        _ => false,
    }
}

fn handle_escape_key(state: &mut NanoSearchState, tx: &mut Tx) -> bool {
    if state.quicklook_open {
        state.quicklook_open = false;
        tx.focus(SEARCH_ROOT_KEY, false);
        if let Some(cb) = state.callbacks.on_quicklook_toggle.clone() {
            cb(false);
        }
        return true;
    }
    if state.context_menu_open || state.syntax_popover_open {
        state.dismiss_popups();
        return true;
    }
    if !state.query.is_empty() {
        state.clear_query();
        if let Some(cb) = state.callbacks.on_query_change.clone() {
            cb("");
        }
        tx.focus(SEARCH_INPUT_KEY, false);
        return true;
    }
    if let Some(cb) = state.callbacks.on_window_close.clone() {
        cb();
        return true;
    }
    false
}

fn handle_ctrl_key(
    state: &mut NanoSearchState,
    ev: &KeyEvent,
    shift: bool,
    tx: &mut Tx,
) -> bool {
    if ev.key == Key::Enter {
        if let Some(idx) = state.selected_index
            && let Some(cb) = state.callbacks.on_reveal_row.clone()
        {
            cb(idx);
            return true;
        }
        return false;
    }

    let letter = match &ev.key {
        Key::Command(c) => Some(c.to_ascii_lowercase()),
        Key::Text(t) if t.len() == 1 => t.chars().next().map(|c| c.to_ascii_lowercase()),
        _ => None,
    };

    match letter {
        Some('f' | 'l') => {
            tx.focus(SEARCH_INPUT_KEY, true);
            true
        }
        Some('c') if shift && !tx.text_focused() => {
            if let Some(idx) = state.selected_index
                && let Some(cb) = state.callbacks.on_copy_path.clone()
            {
                cb(idx);
                return true;
            }
            false
        }
        _ => false,
    }
}

fn parse_digit_hotkey(key: &Key) -> Option<u8> {
    match key {
        Key::Text(s) if s.len() == 1 => {
            let b = s.as_bytes()[0];
            if (b'1'..=b'8').contains(&b) {
                Some(b - b'0')
            } else {
                None
            }
        }
        _ => None,
    }
}
