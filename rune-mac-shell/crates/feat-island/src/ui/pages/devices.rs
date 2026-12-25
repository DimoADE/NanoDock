//! NanoIsland v3 Page 11: Dedicated Wireless Devices Battery Ring Grid Island.
//!
//! Pure declarative Rune UI displaying connected Bluetooth & 2.4G peripherals with native GPU
//! progress rings (`shell_ui::charts::render_progress_ring`), low-battery alerts & resident pinning.

use macos_kit::icons::MacIcon;
use rune::{Color, El, Icon, ScrollSpec, TextStyle, col, el, icon, row, spacer, text};
use shell_island_core::{IslandAction, SenseAction, WirelessDeviceEntry, WirelessTransport};

use shell_ui::charts::{ProgressRingParams, render_progress_ring};
use shell_ui::colors::IslandPalette;
use nano_i18n::UiLocale;
use nano_i18n::island::loc4;
use crate::ui::state::NanoIslandState;

use super::{press_hub_action, wheel_scroll_list};

const MAX_VISIBLE_DEVICES: usize = 9;
const CARDS_PER_ROW: usize = 3;

const ICON_WIRELESS_KEYBOARD: Icon = Icon {
    name: "island-wireless-keyboard",
    view: 16.0,
    body: r#"<rect x="1.5" y="4" width="13" height="8" rx="1.8" fill="none" stroke="currentColor" stroke-width="1.35"/><path d="M3.8 6.6h1.2M6.4 6.6h1.2M9.0 6.6h1.2M11.6 6.6h0.8M3.8 9.2h1.2M6.0 9.2h4.0M11.2 9.2h1.2" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round"/>"#,
};

const ICON_WIRELESS_MOUSE: Icon = Icon {
    name: "island-wireless-mouse",
    view: 16.0,
    body: r#"<rect x="4.2" y="1.8" width="7.6" height="12.4" rx="3.8" fill="none" stroke="currentColor" stroke-width="1.35"/><path d="M8 4.4v2.4" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>"#,
};

const ICON_WIRELESS_GAMEPAD: Icon = Icon {
    name: "island-wireless-gamepad",
    view: 16.0,
    body: r#"<path d="M4.2 5.0h7.6a2.6 2.6 0 0 1 2.5 2.0l0.6 2.8a1.9 1.9 0 0 1-3.2 1.7l-1.4-1.3H5.7l-1.4 1.3a1.9 1.9 0 0 1-3.2-1.7l0.6-2.8a2.6 2.6 0 0 1 2.5-2.0Z" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round"/><path d="M5.2 6.8v2.2M4.1 7.9h2.2" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/><circle cx="10.8" cy="7.3" r="0.7" fill="currentColor"/><circle cx="11.9" cy="8.5" r="0.7" fill="currentColor"/>"#,
};

const ICON_WIRELESS_SPEAKER: Icon = Icon {
    name: "island-wireless-speaker",
    view: 16.0,
    body: r#"<rect x="3.4" y="1.8" width="9.2" height="12.4" rx="2.0" fill="none" stroke="currentColor" stroke-width="1.35"/><circle cx="8" cy="5.1" r="1.0" fill="currentColor"/><circle cx="8" cy="10.0" r="2.2" fill="none" stroke="currentColor" stroke-width="1.25"/>"#,
};

/// Selects the semantic icon for a wireless peripheral across both the expanded Devices grid
/// and the compact horizontal/vertical resident Dynamic Island bar.
pub(crate) fn wireless_device_icon(dev: &WirelessDeviceEntry) -> &'static Icon {
    let cat = dev.category.to_ascii_lowercase();
    if cat.contains("keyboard") || cat.contains("键盘") || cat.contains("鍵盤") {
        &ICON_WIRELESS_KEYBOARD
    } else if cat.contains("mouse")
        || cat.contains("trackpad")
        || cat.contains("鼠标")
        || cat.contains("滑鼠")
        || cat.contains("触控板")
    {
        &ICON_WIRELESS_MOUSE
    } else if cat.contains("gamepad") || cat.contains("controller") || cat.contains("手柄") {
        &ICON_WIRELESS_GAMEPAD
    } else if cat.contains("speaker") || cat.contains("音箱") || cat.contains("扬声器") {
        &ICON_WIRELESS_SPEAKER
    } else if cat.contains("head")
        || cat.contains("audio")
        || cat.contains("ear")
        || cat.contains("bud")
        || cat.contains("耳机")
        || cat.contains("耳機")
    {
        &MacIcon::HEADPHONES_BT
    } else if dev.transport == WirelessTransport::Receiver24Ghz {
        &MacIcon::BOLT_ECO
    } else {
        &MacIcon::BLUETOOTH
    }
}

fn device_icon(dev: &WirelessDeviceEntry) -> &'static Icon {
    wireless_device_icon(dev)
}

fn battery_ring_visual(
    dev: &WirelessDeviceEntry,
    palette: &IslandPalette,
) -> (f32, String, Color) {
    match dev.battery_percent {
        Some(p) => {
            let clamped = p.min(100);
            let color = if dev.low_battery || clamped <= 20 {
                palette.accent_danger
            } else if clamped <= 40 {
                palette.accent_warning
            } else {
                palette.accent_im
            };
            (f32::from(clamped) / 100.0, format!("{clamped}%"), color)
        }
        None if dev.connected => (1.0, "--".to_owned(), palette.accent_hud),
        None => (0.0, "--".to_owned(), palette.text_muted),
    }
}

fn render_top_bar(s: &NanoIslandState, palette: &IslandPalette, locale: UiLocale) -> El {
    let connected = s
        .hub
        .devices
        .wireless_devices
        .iter()
        .filter(|d| d.connected)
        .count();
    let summary = if matches!(locale, UiLocale::EnUs) {
        format!("{connected} connected")
    } else {
        format!(
            "{connected} {}",
            loc4(locale, "台已连接", "台已連線", "台已連線", "connected")
        )
    };
    let refresh_lbl = loc4(locale, "刷新", "重新整理", "重新整理", "Refresh");
    row()
        .key("island-devices-header")
        .w_full()
        .gap(5.0)
        .center_y()
        .child(icon(&MacIcon::HEADPHONES_BT, 11.5).color(palette.accent_hud))
        .child(
            text(summary)
                .font(TextStyle::new(10.5, 560.0).features("'tnum' 1"))
                .color(palette.text_secondary),
        )
        .child(spacer())
        .child(
            row()
                .key("island-devices-refresh")
                .role("button")
                .label(refresh_lbl)
                .h(22.0)
                .px(6.0)
                .gap(3.5)
                .radius(7.0)
                .hover(palette.pill_button_bg)
                .center_y()
                .hit()
                .on_press(press_hub_action(IslandAction::Sense(
                    SenseAction::RefreshWireless,
                )))
                .child(icon(&MacIcon::REFRESH, 11.0).color(palette.text_secondary))
                .child(
                    text(refresh_lbl)
                        .font(TextStyle::new(10.5, 560.0))
                        .color(palette.text_secondary),
                ),
        )
}

fn render_device_card_top(
    dev: &WirelessDeviceEntry,
    idx: usize,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let tag = match dev.transport {
        WirelessTransport::Bluetooth => "BT",
        WirelessTransport::Receiver24Ghz => "2.4G",
    };
    let pinned = dev.pin_on_resident_bar;
    let pin_label = if pinned {
        loc4(locale, "取消常驻置顶", "取消常駐釘選", "取消常駐置頂", "Unpin device")
    } else {
        loc4(locale, "常驻置顶显示", "常駐釘選顯示", "常駐置頂顯示", "Pin device")
    };
    row()
        .w_full().gap(4.0).center_y()
        .child(text(tag).font(TextStyle::new(9.5, 620.0)).color(palette.text_muted))
        .child(spacer())
        .child(
            el().key(format!("island-wireless-pin-{idx}")).role("switch").label(pin_label)
                .size(18.0, 18.0).radius(5.0).hover(palette.pill_button_bg).center().hit()
                .on_press(press_hub_action(IslandAction::Sense(SenseAction::ToggleWirelessPin(dev.device_id.clone()))))
                .child(icon(&MacIcon::PIN_TACK, 10.5).color(if pinned { palette.accent_hud } else { palette.text_muted })),
        )
}

fn render_device_ring_card(
    dev: &WirelessDeviceEntry,
    idx: usize,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let (ratio, pct_text, ring_color) = battery_ring_visual(dev, palette);
    let ring = render_progress_ring(
        &format!("island-wireless-ring-{idx}"),
        ProgressRingParams {
            value_01: ratio,
            diameter_dip: 48.0,
            stroke_dip: 4.5,
            fg_color: ring_color,
            track_color: palette.progress_track,
            center_color: if dev.connected { palette.text_primary } else { palette.text_muted },
            center_label: None,
            center_icon: Some(device_icon(dev)),
        },
    );
    let mut status_row = row().gap(4.0).center().child(
        text(pct_text).font(TextStyle::new(11.5, 680.0).features("'tnum' 1")).color(ring_color),
    );
    if dev.low_battery {
        status_row = status_row.child(text(loc4(locale, "低电", "低電", "低電", "Low")).font(TextStyle::new(9.5, 660.0)).color(palette.accent_danger));
    }
    let mut cell = col()
        .key(format!("island-wireless-card-{idx}"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .px(6.0)
        .py(5.0)
        .gap(4.0)
        .radius(9.0)
        .hover(palette.card_subtle_bg)
        .center()
        .child(render_device_card_top(dev, idx, palette, locale))
        .child(ring)
        .child(status_row)
        .child(
            text(dev.name.clone())
                .font(TextStyle::new(10.5, 580.0))
                .color(if dev.connected {
                    palette.text_primary
                } else {
                    palette.text_muted
                })
                .truncate(),
        );
    if dev.low_battery {
        cell = cell
            .fill(palette.accent_danger.alpha(0.08))
            .border(0.75, palette.accent_danger.alpha(0.35));
    }
    cell
}

/// Renders the dedicated NanoIsland v3 Wireless Devices page.
pub fn render_devices_page(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let locale = s.locale;
    let devices = &s.hub.devices.wireless_devices;
    let body = if devices.is_empty() {
        col()
            .key("island-wireless-empty")
            .w_full()
            .grow(1.0)
            .gap(6.0)
            .center()
            .child(icon(&MacIcon::HEADPHONES_BT, 20.0).color(palette.accent_hud))
            .child(
                text(loc4(
                    locale,
                    "暂未发现蓝牙或 2.4G 外设",
                    "尚未偵測到藍牙或 2.4G 裝置",
                    "暫未發現藍牙或 2.4G 裝置",
                    "No wireless peripherals detected",
                ))
                .font(TextStyle::new(11.5, 580.0))
                .color(palette.text_primary),
            )
    } else {
        let visible: Vec<&WirelessDeviceEntry> = devices.iter().take(MAX_VISIBLE_DEVICES).collect();
        let mut grid = col().key("island-wireless-list").w_full().gap(4.0);
        for (row_idx, chunk) in visible.chunks(CARDS_PER_ROW).enumerate() {
            if row_idx > 0 {
                grid = grid.child(el().w_full().h(0.5).fill(palette.divider.alpha(0.42)));
            }
            let mut line = row().w_full().gap(4.0);
            for (col_idx, dev) in chunk.iter().enumerate() {
                let idx = row_idx * CARDS_PER_ROW + col_idx;
                line = line.child(render_device_ring_card(dev, idx, palette, locale));
            }
            for _ in chunk.len()..CARDS_PER_ROW {
                line = line.child(el().grow(1.0).shrink().min_w(0.0));
            }
            grid = grid.child(line);
        }
        col()
            .key("island-wireless-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .hit()
            .on_wheel_handler(wheel_scroll_list("island-wireless-scroll"))
            .child(grid)
    };

    col()
        .key("island-page-devices")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0)
        .child(render_top_bar(s, palette, locale))
        .child(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_dev(category: &str, transport: WirelessTransport) -> WirelessDeviceEntry {
        WirelessDeviceEntry {
            device_id: "id".into(),
            name: "Device".into(),
            category: category.into(),
            transport,
            connected: true,
            battery_percent: Some(80),
            low_battery: false,
            pin_on_resident_bar: true,
        }
    }

    #[test]
    fn wireless_device_icon_distinguishes_keyboard_mouse_gamepad_speaker_and_headset() {
        assert_eq!(
            wireless_device_icon(&mk_dev("keyboard", WirelessTransport::Bluetooth)).name,
            ICON_WIRELESS_KEYBOARD.name
        );
        assert_eq!(
            wireless_device_icon(&mk_dev("keyboard", WirelessTransport::Receiver24Ghz)).name,
            ICON_WIRELESS_KEYBOARD.name
        );
        assert_eq!(
            wireless_device_icon(&mk_dev("mouse", WirelessTransport::Receiver24Ghz)).name,
            ICON_WIRELESS_MOUSE.name
        );
        assert_eq!(
            wireless_device_icon(&mk_dev("gamepad", WirelessTransport::Bluetooth)).name,
            ICON_WIRELESS_GAMEPAD.name
        );
        assert_eq!(
            wireless_device_icon(&mk_dev("speaker", WirelessTransport::Bluetooth)).name,
            ICON_WIRELESS_SPEAKER.name
        );
        assert_eq!(
            wireless_device_icon(&mk_dev("headset", WirelessTransport::Bluetooth)).name,
            MacIcon::HEADPHONES_BT.name
        );
    }
}
