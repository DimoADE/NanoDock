//! Top-level declarative Liquid Glass window view for NanoArchive (`archive_view`).
//!
//! Layout follows macOS Tahoe split-view geometry: the floating/tiled left sidebar runs the full
//! height of the window with symmetrical top/bottom margins, while the right content column hosts
//! a clean white/matching-bg titlebar (zero redundant top-left branding) above the active page.

use macos_kit::MacTheme;
use macos_kit::overlay_host::DualPlaneOverlayHost;
use macos_kit::tokens::sizes::WINDOW_CORNER_RADIUS_DIP;
use rune::{Color, Cx, El, Key, KeyEvent, Shadow, Side, TextStyle, Tx, col, el, row};
use shell_ui::colors::{FilesColors, files_colors};

use super::bottom_bar::build_bottom_bar;
use super::compress_wizard::build_compress_wizard_view;
use super::dialogs::build_dialog_overlay;
use super::entry_table::build_entry_table;
use super::extract_drawer::build_extract_drawer;
use super::hub::{build_hub_content, build_hub_sidebar};
use super::model::{
    ARCHIVE_BOTTOM_BAR_HEIGHT_DIP, ARCHIVE_TITLEBAR_HEIGHT_DIP, ARCHIVE_TOOLBAR_HEIGHT_DIP,
    ArchiveWindowMode,
};
use super::state::{NanoArchiveState, handle_archive_key_shortcut};
use super::toolbar::{build_explorer_toolbar, build_titlebar, build_toolbar_menu_overlay};
use super::tree_sidebar::build_tree_sidebar;

/// Builds the complete declarative macOS Tahoe / Liquid Glass UI tree for NanoArchive.
pub fn archive_view(state: &NanoArchiveState, cx: &mut Cx<NanoArchiveState>) -> El {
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

    let titlebar = build_titlebar(state, &theme, &colors);
    let (sidebar, right_body) = match state.mode {
        ArchiveWindowMode::Hub => (
            Some(build_hub_sidebar(state, &theme)),
            build_hub_content(state, &theme, &colors),
        ),
        ArchiveWindowMode::Explorer => {
            if let Some(tab) = state.active_tab() {
                let sb = state
                    .sidebar_visible
                    .then(|| build_tree_sidebar(state, tab, &theme, &colors));
                let body = build_explorer_content(state, tab, win_h, &theme, &colors);
                (sb, body)
            } else {
                (
                    Some(build_hub_sidebar(state, &theme)),
                    build_hub_content(state, &theme, &colors),
                )
            }
        }
        ArchiveWindowMode::CompressWizard => (
            None,
            build_compress_wizard_view(state, &theme, &colors),
        ),
    };

    let right_col = col()
        .key("nanoarchive-right-col")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .min_h(0.0)
        .fill(colors.content_bg)
        .child(titlebar)
        .child(right_body);

    let mut split_row = row()
        .key("nanoarchive-window-clip")
        .w_full()
        .h_full()
        .radius(WINDOW_CORNER_RADIUS_DIP)
        .continuous_corners()
        .clip_rounded(WINDOW_CORNER_RADIUS_DIP)
        .fill(colors.content_bg);
    if let Some(sb) = sidebar {
        split_row = split_row.child(sb);
    }
    split_row = split_row.child(right_col);

    let shell = el()
        .key("nanoarchive-window")
        .w_full()
        .h_full()
        .radius(WINDOW_CORNER_RADIUS_DIP)
        .continuous_corners()
        .fill(colors.content_bg)
        .child(split_row);

    let header_h = ARCHIVE_TITLEBAR_HEIGHT_DIP
        + if state.mode == ArchiveWindowMode::Explorer {
            ARCHIVE_TOOLBAR_HEIGHT_DIP
        } else {
            0.0
        };
    let mut overlays = DualPlaneOverlayHost::new(header_h);
    if let Some(dlg) = build_dialog_overlay(state, &theme, &colors) {
        overlays.push_dialog_modal(dlg);
    }
    if let Some(menu) = build_toolbar_menu_overlay(state, win_w, win_h, &theme) {
        overlays.push_topmost(menu);
    }

    shell_ui::settings_window::window_frame(shell, overlays.build_layers(), &theme)
        .key("nanoarchive-root")
        .focusable(true)
        .no_focus_ring()
        .on_mount(|_st: &mut NanoArchiveState, tx: &mut Tx| {
            tx.focus("nanoarchive-root", false);
        })
        .on_key_preview(on_archive_key_preview)
}

fn configure_help_look(cx: &mut Cx<NanoArchiveState>, theme: &MacTheme) {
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

fn build_explorer_content(
    state: &NanoArchiveState,
    tab: &super::model::ArchiveTabState,
    win_h: f32,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let toolbar = build_explorer_toolbar(state, theme, colors);
    let bottom = build_bottom_bar(state, tab, theme, colors);

    let chrome_h = ARCHIVE_TITLEBAR_HEIGHT_DIP
        + ARCHIVE_TOOLBAR_HEIGHT_DIP
        + ARCHIVE_BOTTOM_BAR_HEIGHT_DIP;
    let viewport_h = if state.viewport_height > 120.0 {
        state.viewport_height
    } else {
        (win_h - chrome_h).max(160.0)
    };

    let table = build_entry_table(state, tab, viewport_h, theme, colors);

    let main_col = col()
        .key("archive-explorer-body")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .min_h(0.0)
        .child(toolbar)
        .child(table)
        .child(bottom);

    if state.extract_panel.open {
        row()
            .key("archive-explorer-split-extract")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(main_col)
            .child(
                el().key("archive-extract-drawer-sep")
                    .w(theme.hairline_dip())
                    .h_full()
                    .fill(colors.hairline)
                    .a11y_hidden(),
            )
            .child(build_extract_drawer(state, tab, theme, colors))
    } else {
        main_col
    }
}

fn on_archive_key_preview(
    state: &mut NanoArchiveState,
    ev: &KeyEvent,
    tx: &mut Tx,
) -> bool {
    if ev.key != Key::Escape && tx.text_focused() {
        return false;
    }
    let handled = handle_archive_key_shortcut(state, &ev.key, ev.mods);
    if state.search_focus_requested {
        state.search_focus_requested = false;
        tx.focus("archive-toolbar-search-input", true);
    }
    handled
}
