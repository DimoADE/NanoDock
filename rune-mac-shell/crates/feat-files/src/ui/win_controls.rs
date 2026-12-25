//! Window controls use the same capsule and separators as path navigation.

use macos_kit::{MacTheme, chrome::MacToolbarGroup};
use rune::{Color, El, Icon, Tx, el, icon, row};

use shell_ui::colors::FilesColors;
use shell_ui::i18n::files::files_strings;

use super::model::{FilesAction, FilesWindowAction};
use super::state::NanoFilesState;

const WIN_CTRL_BTN_W_DIP: f32 = 24.0;

pub const WIN_CTRL_BTN_H_DIP: f32 = 28.0;

/// Pure vector 10pt horizontal thin line for Minimize.
const WIN_MINIMIZE_ICON: Icon = Icon {
    name: "win-caption-minimize",
    view: 10.0,
    body: r#"<path d="M0.6 5.0h8.8" fill="none" stroke="currentColor" stroke-width="1.05" stroke-linecap="round"/>"#,
};

/// Pure vector 9.5pt crisp thin-stroke square for Maximize / Restore.
const WIN_MAXIMIZE_ICON: Icon = Icon {
    name: "win-caption-maximize",
    view: 10.0,
    body: r#"<rect x="1.1" y="1.1" width="7.8" height="7.8" rx="1.1" fill="none" stroke="currentColor" stroke-width="1.05"/>"#,
};

/// Pure vector 9.5pt thin diagonal cross for Close.
const WIN_CLOSE_ICON: Icon = Icon {
    name: "win-caption-close",
    view: 10.0,
    body: r#"<path d="M1.3 1.3L8.7 8.7M8.7 1.3L1.3 8.7" fill="none" stroke="currentColor" stroke-width="1.1" stroke-linecap="round"/>"#,
};

/// Builds the Windows 11 top-right caption button group (`─`, `□`, `✕`).
pub fn build_win_controls(state: &NanoFilesState, theme: &MacTheme, colors: &FilesColors) -> El {
    let s = files_strings(state.locale);
    let fg = if state.window_active {
        colors.win_ctrl_fg
    } else {
        colors.win_ctrl_fg_inactive
    };

    let min_btn = caption_button(
        "nanofiles-win-minimize",
        &WIN_MINIMIZE_ICON,
        10.0,
        s.win_minimize,
        fg,
        colors.win_ctrl_hover_bg,
        |st: &mut NanoFilesState, tx: &mut Tx| {
            st.dispatch(FilesAction::Window(FilesWindowAction::Minimize));
            tx.minimize();
        },
    );

    let max_btn = caption_button(
        "nanofiles-win-maximize",
        &WIN_MAXIMIZE_ICON,
        9.5,
        s.win_maximize,
        fg,
        colors.win_ctrl_hover_bg,
        |st: &mut NanoFilesState, tx: &mut Tx| {
            st.dispatch(FilesAction::Window(FilesWindowAction::Zoom));
            tx.toggle_maximized();
        },
    );

    let close_btn = build_close_button(s.win_close, fg, colors);

    super::toolbar::capsule(
        MacToolbarGroup::new()
            .key("nanofiles-win-controls")
            .item(min_btn)
            .separator()
            .item(max_btn)
            .separator()
            .item(close_btn),
        theme,
    )
}

fn caption_button(
    key: &'static str,
    glyph: &'static Icon,
    glyph_sz: f32,
    label: &'static str,
    fg: Color,
    hover_bg: Color,
    on_press: impl Fn(&mut NanoFilesState, &mut Tx) + 'static,
) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .help(label)
        .size(WIN_CTRL_BTN_W_DIP, WIN_CTRL_BTN_W_DIP)
        .radius(12.0)
        .center()
        .hover(hover_bg)
        .no_window_drag()
        .hit()
        .on_press(on_press)
        .child(icon(glyph, glyph_sz).color(fg).a11y_hidden())
}

fn build_close_button(label: &'static str, fg: Color, colors: &FilesColors) -> El {
    el().key("nanofiles-win-close")
        .role("button")
        .label(label)
        .help(label)
        .size(WIN_CTRL_BTN_W_DIP, WIN_CTRL_BTN_W_DIP)
        .radius(12.0)
        .hover_group()
        .hover(colors.win_ctrl_close_hover_bg)
        .no_window_drag()
        .hit()
        .on_press(|st: &mut NanoFilesState, tx: &mut Tx| {
            st.dispatch(FilesAction::Window(FilesWindowAction::Close));
            tx.close_window();
        })
        .child(
            row()
                .size(WIN_CTRL_BTN_W_DIP, WIN_CTRL_BTN_W_DIP)
                .radius(12.0)
                .center()
                .a11y_hidden()
                .child(
                    icon(&WIN_CLOSE_ICON, 9.5)
                        .color(fg)
                        .group_opacity(1.0, 0.0)
                        .a11y_hidden(),
                ),
        )
        .child(
            row()
                .absolute(0.0, 0.0)
                .size(WIN_CTRL_BTN_W_DIP, WIN_CTRL_BTN_W_DIP)
                .radius(12.0)
                .center()
                .a11y_hidden()
                .child(
                    icon(&WIN_CLOSE_ICON, 9.5)
                        .color(colors.win_ctrl_close_hover_fg)
                        .group_opacity(0.0, 1.0)
                        .a11y_hidden(),
                ),
        )
}
