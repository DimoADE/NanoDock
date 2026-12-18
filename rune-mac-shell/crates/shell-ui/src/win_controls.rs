//! Shared Windows 11 style top-right window caption buttons (`─`, `□`, `✕`) used across
//! standalone desktop windows (NanoFiles, NanoDock Settings, NanoMonitor, and Widget Library).

use macos_kit::MacTheme;
use rune::{Color, El, Icon, Shadow, Tx, el, icon, row};

use crate::UiLocale;
use crate::colors::files_colors;
use crate::i18n::files::files_strings;

/// Standard Windows 11 caption button width in DIPs.
pub const WIN_CTRL_BTN_W_DIP: f32 = 42.0;

/// Standard Windows 11 caption button height in DIPs.
pub const WIN_CTRL_BTN_H_DIP: f32 = 34.0;

/// Total width of the 3-button caption group (`Minimize`, `Maximize`, `Close`) in DIPs.
pub const WIN_CTRL_GROUP_W_DIP: f32 = WIN_CTRL_BTN_W_DIP * 3.0;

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

/// Visual parameters for the shared top-right window caption buttons.
#[derive(Clone, Copy, Debug)]
pub struct WinControlsStyle {
    pub locale: UiLocale,
    pub dark: bool,
    pub reduce_transparency: bool,
    pub window_active: bool,
}

/// Builds the Windows 11 top-right caption button group (`─`, `□`, `✕`).
pub fn build_caption_controls<S: 'static>(
    key_prefix: &'static str,
    style: WinControlsStyle,
    on_minimize: impl Fn(&mut S, &mut Tx) + 'static,
    on_maximize: impl Fn(&mut S, &mut Tx) + 'static,
    on_close: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    let s = files_strings(style.locale);
    let colors = files_colors(style.dark, style.reduce_transparency);
    let fg = if style.window_active {
        colors.win_ctrl_fg
    } else {
        colors.win_ctrl_fg_inactive
    };

    let min_btn = caption_button(
        format!("{key_prefix}-win-minimize"),
        &WIN_MINIMIZE_ICON,
        10.0,
        s.win_minimize,
        fg,
        colors.win_ctrl_hover_bg,
        on_minimize,
    );

    let max_btn = caption_button(
        format!("{key_prefix}-win-maximize"),
        &WIN_MAXIMIZE_ICON,
        9.5,
        s.win_maximize,
        fg,
        colors.win_ctrl_hover_bg,
        on_maximize,
    );

    let close_btn = build_close_button(
        format!("{key_prefix}-win-close"),
        s.win_close,
        fg,
        colors.win_ctrl_close_hover_bg,
        colors.win_ctrl_close_hover_fg,
        on_close,
    );

    row()
        .key(format!("{key_prefix}-win-controls"))
        .h(WIN_CTRL_BTN_H_DIP)
        .no_window_drag()
        .child(min_btn)
        .child(max_btn)
        .child(close_btn)
}

/// Pins a top-right caption button group flush to the top-right corner (`right: 0, top: 0`)
/// inside a rounded window frame.
pub fn pin_top_right_controls(key: &'static str, controls: El) -> El {
    row()
        .key(key)
        .pin(None, Some(0.0), Some(0.0), None)
        .child(controls)
}

/// Settings-aligned floating sidebar surface (`theme.window_bg()` + soft elevation shadow),
/// shared across Settings, NanoFiles, NanoMonitor, and Widget Library so all floating sidebars
/// have identical background color and shadow treatment.
pub fn settings_floating_sidebar_surface(panel: El, theme: &MacTheme, radius: f32) -> El {
    el().w_full()
        .h_full()
        .min_h(0.0)
        .radius(radius)
        .box_shadow(Shadow::core_animation(
            0.0,
            2.0,
            7.0,
            Color::BLACK.alpha(if theme.dark { 0.36 } else { 0.14 }),
        ))
        .child(panel.fill(theme.window_bg()).clip_rounded(radius))
}

/// Settings-aligned tiled edge-to-edge sidebar surface (`theme.window_bg()` + crisp hairline
/// divider), shared across Settings, NanoFiles, NanoMonitor, and Widget Library.
pub fn settings_tiled_sidebar_surface(panel: El, theme: &MacTheme, _window_active: bool) -> El {
    let hairline = theme.hairline_dip();
    let divider = if theme.dark {
        Color::WHITE.alpha(0.09)
    } else {
        Color::BLACK.alpha(0.08)
    };
    panel
        .fill(theme.window_bg())
        .border_sides([0.0, hairline, 0.0, 0.0], divider)
}

fn caption_button<S: 'static>(
    key: String,
    glyph: &'static Icon,
    glyph_sz: f32,
    label: &'static str,
    fg: Color,
    hover_bg: Color,
    on_press: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .help(label)
        .size(WIN_CTRL_BTN_W_DIP, WIN_CTRL_BTN_H_DIP)
        .center()
        .hover(hover_bg)
        .no_window_drag()
        .hit()
        .on_press(on_press)
        .child(icon(glyph, glyph_sz).color(fg).a11y_hidden())
}

fn build_close_button<S: 'static>(
    key: String,
    label: &'static str,
    fg: Color,
    hover_bg: Color,
    hover_fg: Color,
    on_press: impl Fn(&mut S, &mut Tx) + 'static,
) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .help(label)
        .size(WIN_CTRL_BTN_W_DIP, WIN_CTRL_BTN_H_DIP)
        .hover_group()
        .hover(hover_bg)
        .no_window_drag()
        .hit()
        .on_press(on_press)
        .child(
            row()
                .size(WIN_CTRL_BTN_W_DIP, WIN_CTRL_BTN_H_DIP)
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
                .size(WIN_CTRL_BTN_W_DIP, WIN_CTRL_BTN_H_DIP)
                .center()
                .a11y_hidden()
                .child(
                    icon(&WIN_CLOSE_ICON, 9.5)
                        .color(hover_fg)
                        .group_opacity(0.0, 1.0)
                        .a11y_hidden(),
                ),
        )
}

#[cfg(test)]
mod tests {
    use rune::{Env, Runtime};

    use super::{WIN_CTRL_BTN_H_DIP, WIN_CTRL_BTN_W_DIP, WIN_CTRL_GROUP_W_DIP};

    fn assert_top_right_controls<S: 'static>(
        rt: &Runtime<S>,
        prefix: &str,
        win_w: f32,
        chrome_key: &str,
    ) {
        let lights_key = format!("{chrome_key}-lights-anchor");
        assert!(
            rt.presented(&lights_key).is_none(),
            "{chrome_key} should hide top-left traffic lights"
        );
        let group_rect = rt
            .presented(&format!("{prefix}-win-controls"))
            .expect("top-right caption controls")
            .0;
        assert!(
            (group_rect[0] + group_rect[2] - win_w).abs() < 1.5,
            "{prefix} caption group must align flush to right edge: rect={group_rect:?}, win_w={win_w}"
        );
        assert!(
            group_rect[1].abs() < 1.5,
            "{prefix} caption group must align flush to top edge: rect={group_rect:?}"
        );
        assert!(
            (group_rect[2] - WIN_CTRL_GROUP_W_DIP).abs() < 1.0
                && (group_rect[3] - WIN_CTRL_BTN_H_DIP).abs() < 1.0
        );
        let min_rect = rt
            .presented(&format!("{prefix}-win-minimize"))
            .expect("minimize button")
            .0;
        let max_rect = rt
            .presented(&format!("{prefix}-win-maximize"))
            .expect("maximize button")
            .0;
        let close_rect = rt
            .presented(&format!("{prefix}-win-close"))
            .expect("close button")
            .0;
        assert!(min_rect[0] < max_rect[0] && max_rect[0] < close_rect[0]);
        assert!((close_rect[2] - WIN_CTRL_BTN_W_DIP).abs() < 1.0);
    }

    #[test]
    fn settings_monitor_and_gallery_mount_top_right_caption_controls() {
        // 1. NanoDock Settings window
        let settings_size = crate::settings_window::SIZE;
        let mut settings_rt = Runtime::new(
            crate::settings_window::SettingsState::default(),
            crate::settings_window::view,
            settings_size,
            Env::new(true, 1.0),
        );
        settings_rt.frame(0.0);
        assert_top_right_controls(&settings_rt, "settings", settings_size.0, "settings-window");

        // 2. NanoMonitor window (verify toolbar search stays left of caption buttons)
        let mon_size = crate::monitor::SIZE;
        let mut mon_state = crate::monitor::demo_state(crate::UiLocale::ZhCn, true, false);
        mon_state.active_tab = crate::monitor::MonitorTab::Processes;
        let mut mon_rt = Runtime::new(mon_state, crate::monitor::view, mon_size, Env::new(true, 1.0));
        mon_rt.frame(0.0);
        assert_top_right_controls(&mon_rt, "monitor", mon_size.0, "monitor-window");
        let controls_rect = mon_rt.presented("monitor-win-controls").unwrap().0;
        let search_rect = mon_rt.presented("monitor-toolbar-search").unwrap().0;
        assert!(
            search_rect[0] + search_rect[2] <= controls_rect[0] - 4.0,
            "NanoMonitor toolbar search must not overlap top-right caption buttons: search={search_rect:?}, controls={controls_rect:?}"
        );

        // 3. Widget Library window
        let gal_size = crate::popover::gallery_window::SIZE;
        let mut gal_rt = Runtime::new(
            crate::popover::gallery_window::Gallery::default(),
            crate::popover::gallery_window::view,
            gal_size,
            Env::new(true, 1.0),
        );
        gal_rt.frame(0.0);
        assert_top_right_controls(&gal_rt, "gallery", gal_size.0, "widget-library");
    }

    #[test]
    fn tiled_sidebar_toggles_floating_vs_edge_to_edge_across_all_four_windows() {
        // 1. Settings window
        let mut settings_state = crate::settings_window::SettingsState::default();
        settings_state.data.tiled_sidebar = false;
        let mut settings_rt = Runtime::new(
            settings_state,
            crate::settings_window::view,
            crate::settings_window::SIZE,
            Env::new(true, 1.0),
        );
        settings_rt.frame(0.0);
        let float_panel = settings_rt.presented("settings-sidebar-panel").unwrap().0;
        assert!(float_panel[0] >= 7.0, "floating settings sidebar should have 8pt inset: {float_panel:?}");
        settings_rt.update(|s, _| s.data.tiled_sidebar = true);
        settings_rt.frame(0.0);
        let tiled_panel = settings_rt.presented("settings-sidebar-panel").unwrap().0;
        assert!(tiled_panel[0] <= 1.0, "tiled settings sidebar should sit flush to left edge: {tiled_panel:?}");

        // 2. Widget Library window
        let mut gal_rt = Runtime::new(
            crate::popover::gallery_window::Gallery::default(),
            crate::popover::gallery_window::view,
            crate::popover::gallery_window::SIZE,
            Env::new(true, 1.0),
        );
        gal_rt.frame(0.0);
        let gal_float = gal_rt.presented("gallery-sidebar-panel").unwrap().0;
        assert!(gal_float[0] >= 7.0, "floating gallery sidebar should have 8pt inset: {gal_float:?}");
        gal_rt.update(|s, _| s.tiled_sidebar = true);
        gal_rt.frame(0.0);
        let gal_tiled = gal_rt.presented("gallery-sidebar-panel").unwrap().0;
        assert!(gal_tiled[0] <= 1.0, "tiled gallery sidebar should sit flush to left edge: {gal_tiled:?}");

        // 3. NanoFiles window
        let mut files_state = crate::files::NanoFilesState::sample_state(true, false, false);
        files_state.tiled_sidebar = false;
        let mut files_rt = Runtime::new(
            files_state,
            crate::files::files_view,
            crate::files::NANOFILES_DEFAULT_SIZE,
            Env::new(true, 1.0),
        );
        files_rt.frame(0.0);
        let files_float = files_rt.presented("nanofiles-sidebar-panel").unwrap().0;
        assert!(files_float[0] >= 7.0, "floating NanoFiles sidebar should have 8pt inset: {files_float:?}");
        files_rt.update(|s, _| s.tiled_sidebar = true);
        files_rt.frame(1.0);
        let files_tiled = files_rt.presented("nanofiles-sidebar-panel").unwrap().0;
        assert!(files_tiled[0] <= 1.0, "tiled NanoFiles sidebar should sit flush to left edge: {files_tiled:?}");

        // 4. NanoMonitor window
        let mut mon_state = crate::monitor::demo_state(crate::UiLocale::ZhCn, true, false);
        mon_state.tiled_sidebar = false;
        let mut mon_rt = Runtime::new(
            mon_state,
            crate::monitor::view,
            crate::monitor::SIZE,
            Env::new(true, 1.0),
        );
        mon_rt.frame(0.0);
        let mon_float = mon_rt.presented("monitor-sidebar-panel").unwrap().0;
        assert!(mon_float[0] >= 7.0, "floating NanoMonitor sidebar should have 8pt inset: {mon_float:?}");
        mon_rt.update(|s, _| s.tiled_sidebar = true);
        mon_rt.frame(1.0);
        let mon_tiled = mon_rt.presented("monitor-sidebar-panel").unwrap().0;
        assert!(mon_tiled[0] <= 1.0, "tiled NanoMonitor sidebar should sit flush to left edge: {mon_tiled:?}");
    }
}
