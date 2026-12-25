//! Top-level declarative view entrypoint for the standalone NanoMonitor v2 window.

use macos_kit::MacTheme;
use macos_kit::chrome::{MacToolbar, MacWindowChrome, WindowChromeConfig};
use rune::{Cx, El, Key, KeyEvent, Tx, col, row};

use shell_ui::settings_window::window_frame_with_controls;
use shell_ui::win_controls::{
    WIN_CTRL_GROUP_W_DIP, WinControlsStyle, build_caption_controls, pin_top_right_controls,
};

use super::device_drawer::build_device_drawer;
use super::governor_view::build_governor_view;
use super::model::MonitorTab;
use super::overlays::build_overlay_layers;
use super::overview_view::build_overview_view;
use super::ports_view::build_ports_view;
use super::process_table::build_process_table_area;
use super::services_view::build_services_view;
use super::sidebar::build_sidebar;
use super::startup_view::build_startup_view;
use super::state::NanoMonitorState;
use super::toolbar::build_toolbar_slots;

/// Builds the complete macOS 27 Liquid Glass NanoMonitor v2 window view tree.
pub fn view(s: &NanoMonitorState, cx: &mut Cx<NanoMonitorState>) -> El {
    cx.zoom(shell_ui::tokens::shell_scale() as f32);
    let (width, height) = cx.window_size();
    let theme = MacTheme {
        dark: s.dark,
        dpi_scale: cx.env().scale,
        reduce_transparency: s.reduce_transparency,
        reduce_motion: s.reduce_motion,
        ..Default::default()
    };

    let mut popup_layer = Vec::new();
    let toolbar_slots = build_toolbar_slots(s, &theme);
    let header_h = WindowChromeConfig::UnifiedToolbar.total_header_height_dip(true);
    let content_h = (height - header_h).max(120.0);

    let main_content = build_main_content(s, &theme, content_h);
    let sidebar = build_sidebar(s, &theme, &mut popup_layer).h(height).min_h(0.0);

    let mut chrome_builder = MacWindowChrome::new(WindowChromeConfig::UnifiedToolbar)
        .key("monitor-window")
        .title(toolbar_slots.title)
        .size(width, height)
        .window_active(s.window_active)
        .shadow_headroom(Some(0.0))
        .hide_traffic_lights(true)
        .toolbar(MacToolbar::new().trailing_inset(WIN_CTRL_GROUP_W_DIP))
        .sidebar(sidebar)
        .content(main_content);

    for item in toolbar_slots.trailing {
        chrome_builder = chrome_builder.toolbar_trailing(item);
    }

    let chrome = chrome_builder.build(&theme);
    let win_controls = pin_top_right_controls(
        "monitor-win-controls-top-right",
        build_caption_controls(
            "monitor",
            WinControlsStyle {
                locale: s.locale,
                dark: s.dark,
                reduce_transparency: s.reduce_transparency,
                window_active: s.window_active,
            },
            |_: &mut NanoMonitorState, tx: &mut Tx| tx.minimize(),
            |_: &mut NanoMonitorState, tx: &mut Tx| tx.toggle_maximized(),
            |_: &mut NanoMonitorState, tx: &mut Tx| tx.close_window(),
        ),
    );
    let layers = build_overlay_layers(s, &theme, (width, height), popup_layer);

    window_frame_with_controls(chrome, win_controls, layers, &theme)
        .on_background_press(|state: &mut NanoMonitorState, _tx: &mut Tx| {
            state.open_interval_popup = false;
            if state.context_menu.take().is_some() {
                state.sync_frozen_order();
            }
        })
        .on_key_preview(|state: &mut NanoMonitorState, ev: &KeyEvent, _tx: &mut Tx| {
            if ev.key == Key::Escape {
                state.dismiss_topmost_overlay()
            } else {
                false
            }
        })
}

fn build_main_content(s: &NanoMonitorState, theme: &MacTheme, content_h: f32) -> El {
    let tab_key = format!("monitor-content-tab-{}", s.active_tab.index());
    match s.active_tab {
        MonitorTab::Overview => col()
            .key(tab_key)
            .w_full()
            .h(content_h)
            .min_h(0.0)
            .child(build_overview_view(s, theme)),
        MonitorTab::Processes => col()
            .key(tab_key)
            .w_full()
            .h(content_h)
            .min_h(0.0)
            .child(build_process_table_area(s, theme, content_h)),
        MonitorTab::Cpu
        | MonitorTab::Memory
        | MonitorTab::Gpu
        | MonitorTab::Disk
        | MonitorTab::Network => {
            let mut split = row()
                .key(tab_key)
                .w_full()
                .h(content_h)
                .min_h(0.0)
                .child(build_process_table_area(s, theme, content_h));
            if s.device_drawer_open {
                split = split.child(build_device_drawer(s, theme));
            }
            split
        }
        MonitorTab::Startup => col()
            .key("monitor-content-startup")
            .w_full()
            .h(content_h)
            .min_h(0.0)
            .child(build_startup_view(s, theme, content_h)),
        MonitorTab::Services => col()
            .key("monitor-content-services")
            .w_full()
            .h(content_h)
            .min_h(0.0)
            .child(build_services_view(s, theme, content_h)),
        MonitorTab::Ports => col()
            .key("monitor-content-ports")
            .w_full()
            .h(content_h)
            .min_h(0.0)
            .child(build_ports_view(s, theme, content_h)),
        MonitorTab::Governor => col()
            .key("monitor-content-governor")
            .w_full()
            .h(content_h)
            .min_h(0.0)
            .child(build_governor_view(s, theme)),
    }
}
