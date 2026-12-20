//! Liquid Glass right-click context menu overlay for NanoSearch result rows.

use macos_kit::MacTheme;
use macos_kit::icons::MacIcon;
use macos_kit::overlays::{MacMenu, MacMenuItem};
use rune::{El, Spring, Transition, el};

use super::model::{
    NanoSearchCallbacks, NanoSearchContextActionCallback, NanoSearchRowCallback, SearchContextAction,
    SearchContextMenuTarget,
};
use super::state::NanoSearchState;
use super::strings::search_strings;

const MENU_WIDTH_DIP: f32 = 232.0;
const MENU_EDGE_MARGIN_DIP: f32 = 8.0;
const MENU_ESTIMATED_HEIGHT_DIP: f32 = 212.0;

fn dispatch_verified_context_action(
    st: &mut NanoSearchState,
    expected: &SearchContextMenuTarget,
    action: SearchContextAction,
    on_context_action: &Option<NanoSearchContextActionCallback>,
    legacy_cb: &Option<NanoSearchRowCallback>,
) {
    let valid = st
        .active_context_menu_target()
        .is_some_and(|live| live == expected);
    st.close_context_menu();
    if !valid {
        return;
    }
    if let Some(cb) = on_context_action {
        cb(action, expected.clone());
    } else if let Some(cb) = legacy_cb {
        cb(expected.row_idx);
    }
}

/// Builds the viewport-clamped Liquid Glass context menu when `state.context_menu_open` is true
/// and its bound target still matches the live result snapshot.
pub(crate) fn build_context_menu_overlay(
    state: &NanoSearchState,
    callbacks: &NanoSearchCallbacks,
    win_w: f32,
    win_h: f32,
    theme: &MacTheme,
) -> Option<El> {
    let target = state.active_context_menu_target()?.clone();

    let s = search_strings(state.locale);
    let on_ctx = callbacks.on_context_action.clone();
    let on_open = callbacks.on_open_row.clone();
    let on_reveal = callbacks.on_reveal_row.clone();
    let on_ql = callbacks.on_quicklook_toggle.clone();
    let on_copy = callbacks.on_copy_path.clone();
    let on_term = callbacks.on_open_terminal.clone();
    let on_trash = callbacks.on_trash_row.clone();

    let t_open = target.clone();
    let ctx_open = on_ctx.clone();
    let t_reveal = target.clone();
    let ctx_reveal = on_ctx.clone();
    let t_ql = target.clone();
    let t_copy = target.clone();
    let ctx_copy = on_ctx.clone();
    let t_term = target.clone();
    let ctx_term = on_ctx.clone();
    let t_trash = target;
    let ctx_trash = on_ctx;

    let menu = MacMenu::new()
        .key("nanosearch-context-menu")
        .item_key_prefix("ns-ctx")
        .reserve_icon_gutter(true)
        .item(
            MacMenuItem::new("open", s.action_open)
                .icon(&MacIcon::PLAY)
                .shortcut("Enter")
                .on_select(move |st: &mut NanoSearchState| {
                    dispatch_verified_context_action(
                        st,
                        &t_open,
                        SearchContextAction::Open,
                        &ctx_open,
                        &on_open,
                    );
                }),
        )
        .item(
            MacMenuItem::new("reveal", s.action_reveal)
                .icon(&MacIcon::FOLDER)
                .shortcut("Ctrl+Enter")
                .on_select(move |st: &mut NanoSearchState| {
                    dispatch_verified_context_action(
                        st,
                        &t_reveal,
                        SearchContextAction::Reveal,
                        &ctx_reveal,
                        &on_reveal,
                    );
                }),
        )
        .item(
            MacMenuItem::new("quicklook", s.action_quicklook)
                .icon(&MacIcon::EYE)
                .shortcut("Space")
                .on_select(move |st: &mut NanoSearchState| {
                    let valid = st
                        .active_context_menu_target()
                        .is_some_and(|live| live == &t_ql);
                    st.close_context_menu();
                    if !valid {
                        return;
                    }
                    st.quicklook_open = true;
                    if let Some(cb) = &on_ql {
                        cb(true);
                    }
                }),
        )
        .separator()
        .item(
            MacMenuItem::new("copy-path", s.action_copy_path)
                .icon(&MacIcon::DOC)
                .shortcut("Ctrl+Shift+C")
                .on_select(move |st: &mut NanoSearchState| {
                    dispatch_verified_context_action(
                        st,
                        &t_copy,
                        SearchContextAction::CopyPath,
                        &ctx_copy,
                        &on_copy,
                    );
                }),
        )
        .item(
            MacMenuItem::new("terminal", s.action_terminal)
                .icon(&MacIcon::TERMINAL)
                .on_select(move |st: &mut NanoSearchState| {
                    dispatch_verified_context_action(
                        st,
                        &t_term,
                        SearchContextAction::OpenTerminal,
                        &ctx_term,
                        &on_term,
                    );
                }),
        )
        .separator()
        .item(
            MacMenuItem::new("trash", s.action_trash)
                .icon(&MacIcon::TRASH)
                .destructive(true)
                .shortcut("Del")
                .on_select(move |st: &mut NanoSearchState| {
                    dispatch_verified_context_action(
                        st,
                        &t_trash,
                        SearchContextAction::Trash,
                        &ctx_trash,
                        &on_trash,
                    );
                }),
        );

    let max_x = (win_w - MENU_WIDTH_DIP - MENU_EDGE_MARGIN_DIP).max(MENU_EDGE_MARGIN_DIP);
    let max_y = (win_h - MENU_ESTIMATED_HEIGHT_DIP - MENU_EDGE_MARGIN_DIP).max(MENU_EDGE_MARGIN_DIP);
    let x = state.context_menu_pos[0].clamp(MENU_EDGE_MARGIN_DIP, max_x);
    let y = state.context_menu_pos[1].clamp(MENU_EDGE_MARGIN_DIP, max_y);
    let width = MENU_WIDTH_DIP.min((win_w - x - MENU_EDGE_MARGIN_DIP).max(120.0));
    let max_height = (win_h - y - MENU_EDGE_MARGIN_DIP).max(120.0);

    let built = menu
        .width(width)
        .min_width(width)
        .max_width(width)
        .max_height(max_height)
        .no_shadow_margin()
        .liquid_glass(true)
        .animated(false)
        .build(theme);

    Some(
        el().key("nanosearch-ctx-backdrop")
            .w_full()
            .h_full()
            .transition(Transition::none())
            .motion(Spring::NONE)
            .instant_changes()
            .on_background_press(|st: &mut NanoSearchState| {
                st.close_context_menu();
            })
            .child(
                el().absolute(x, y)
                    .transition(Transition::none())
                    .motion(Spring::NONE)
                    .child(built),
            ),
    )
}
