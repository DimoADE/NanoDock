//! NanoIsland v2 Page: Bluetooth & Wireless Peripherals + Real-Time Network & TUN Proxy.
//!
//! Cohesively pairs wireless connectivity (BT / 2.4G peripheral battery & pinning) with live
//! network throughput & proxy exit status. Pure declarative Rune UI (zero inline RGBA, Gate 20).

use macos_kit::icons::MacIcon;
use rune::{Color, El, Icon, ScrollSpec, Spring, TextStyle, col, el, icon, row, spacer, text};
use shell_island_core::{
    IslandAction, NetworkProxySummary, SenseAction, WirelessDeviceEntry, WirelessTransport,
};

use crate::colors::IslandPalette;
use crate::i18n::UiLocale;
use crate::island::copy::loc4;
use crate::island::state::{NanoIslandState, format_network_rate};

use super::press_hub_action;

const MAX_VISIBLE_DEVICES: usize = 10;

fn device_icon(dev: &WirelessDeviceEntry) -> &'static Icon {
    let cat = dev.category.to_ascii_lowercase();
    if cat.contains("head") || cat.contains("audio") || cat.contains("ear") || cat.contains("bud") {
        &MacIcon::HEADPHONES_BT
    } else if dev.transport == WirelessTransport::Receiver24Ghz {
        &MacIcon::BOLT_ECO
    } else {
        &MacIcon::BLUETOOTH
    }
}

fn render_divider(palette: &IslandPalette) -> El {
    el().w_full().h(0.75).fill(palette.divider)
}

fn render_empty_state(
    key: &'static str,
    glyph: &'static Icon,
    accent: Color,
    title: &'static str,
    palette: &IslandPalette,
) -> El {
    col()
        .key(key)
        .w_full()
        .grow(1.0)
        .gap(6.0)
        .center()
        .child(icon(glyph, 20.0).color(accent))
        .child(text(title).font(TextStyle::new(12.0, 600.0)).color(palette.text_primary))
}

fn render_battery_bar(
    key: String,
    percent: Option<u8>,
    low: bool,
    palette: &IslandPalette,
) -> (El, String, Color) {
    let (ratio, pct_text, fill) = match percent {
        Some(p) => {
            let clamped = p.min(100);
            let color = if low || clamped <= 20 {
                palette.accent_danger
            } else if clamped <= 40 {
                palette.accent_warning
            } else {
                palette.accent_privacy_cam
            };
            (f32::from(clamped) / 100.0, format!("{clamped}%"), color)
        }
        None => (0.0, "--".to_owned(), palette.text_muted),
    };

    let mut track = row()
        .key(key)
        .grow(1.0)
        .h(3.5)
        .radius(1.75)
        .clip_rounded(1.75)
        .fill(palette.progress_track);
    if ratio >= 0.999 {
        track = track.child(el().grow(1.0).h(3.5).radius(1.75).fill(fill).motion(Spring::NONE));
    } else if ratio > 0.005 {
        track = track
            .child(el().grow(ratio).h(3.5).radius(1.75).fill(fill).motion(Spring::NONE))
            .child(el().grow(1.0 - ratio).h(3.5));
    }
    (track, pct_text, fill)
}

fn render_subtab_chip(
    key: &'static str,
    label: &'static str,
    target_tab: u8,
    active: bool,
    badge: Option<(Option<String>, Color)>,
    palette: &IslandPalette,
) -> El {
    let fg = if active { palette.text_primary } else { palette.text_secondary };
    let mut label_row = row()
        .gap(4.0)
        .center_y()
        .child(text(label).font(TextStyle::new(11.0, if active { 650.0 } else { 500.0 })).color(fg));

    if let Some((badge_text, color)) = badge {
        label_row = label_row.child(el().size(5.0, 5.0).radius(2.5).fill(color));
        if let Some(txt) = badge_text {
            label_row = label_row.child(
                text(txt).font(TextStyle::new(10.5, 640.0).features("'tnum' 1")).color(color),
            );
        }
    }

    let indicator = if active {
        el().w(14.0).h(2.0).radius(1.0).fill(palette.accent_hud)
    } else {
        el().w(14.0).h(2.0)
    };

    col()
        .key(key)
        .role("tab")
        .label(label)
        .h(24.0)
        .px(6.0)
        .gap(2.0)
        .radius(7.0)
        .hover(palette.pill_button_bg)
        .center()
        .hit()
        .on_press(press_hub_action(IslandAction::Sense(
            SenseAction::SetDevicesSubTab(target_tab),
        )))
        .child(label_row)
        .child(indicator)
}

fn render_header(s: &NanoIslandState, palette: &IslandPalette, locale: UiLocale) -> El {
    let tab = s.hub.devices.active_subtab;
    let connected_bt = s
        .hub
        .devices
        .wireless_devices
        .iter()
        .filter(|d| d.connected)
        .count();
    let bt_badge = (connected_bt > 0).then(|| (Some(connected_bt.to_string()), palette.accent_hud));
    let net_badge = s
        .hub
        .perf
        .proxy
        .tun_active
        .then_some((Some("TUN".to_owned()), palette.accent_network_down));

    let mut bar = row()
        .key("island-devices-header")
        .w_full()
        .gap(4.0)
        .center_y()
        .child(render_subtab_chip(
            "island-devices-tab-wireless",
            loc4(locale, "无线外设", "無線裝置", "無線裝置", "Wireless"),
            0,
            tab == 0,
            bt_badge,
            palette,
        ))
        .child(render_subtab_chip(
            "island-devices-tab-network",
            loc4(locale, "网络与代理", "網路與代理", "網絡與代理", "Network & Proxy"),
            1,
            tab == 1,
            net_badge,
            palette,
        ))
        .child(spacer());

    if tab == 0 {
        bar = bar.child(
            el().key("island-devices-refresh")
                .role("button")
                .label(loc4(locale, "刷新外设", "重新整理裝置", "重新整理裝置", "Refresh"))
                .size(22.0, 22.0)
                .radius(7.0)
                .hover(palette.pill_button_bg)
                .center()
                .hit()
                .on_press(press_hub_action(IslandAction::Sense(SenseAction::RefreshWireless)))
                .child(icon(&MacIcon::REFRESH, 12.0).color(palette.text_secondary)),
        );
    }
    bar
}

fn render_wireless_pin_btn(
    dev: &WirelessDeviceEntry,
    idx: usize,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let dev_id = dev.device_id.clone();
    let pinned = dev.pin_on_resident_bar;
    let label = if pinned {
        loc4(locale, "取消常驻置顶", "取消常駐釘選", "取消常駐置頂", "Unpin device")
    } else {
        loc4(locale, "常驻置顶显示", "常駐釘選顯示", "常駐置頂顯示", "Pin device")
    };
    el().key(format!("island-wireless-pin-{idx}"))
        .role("button")
        .label(label)
        .size(22.0, 22.0)
        .radius(6.0)
        .hover(palette.pill_button_bg)
        .center()
        .hit()
        .on_press(press_hub_action(IslandAction::Sense(
            SenseAction::ToggleWirelessPin(dev_id),
        )))
        .child(icon(&MacIcon::PIN_TACK, 12.0).color(if pinned {
            palette.accent_hud
        } else {
            palette.text_muted
        }))
}

fn render_wireless_row(
    dev: &WirelessDeviceEntry,
    idx: usize,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let tag = match dev.transport {
        WirelessTransport::Bluetooth => "BT",
        WirelessTransport::Receiver24Ghz => "2.4G",
    };
    let (bar, pct_text, bar_color) = render_battery_bar(
        format!("island-wireless-bar-{idx}"),
        dev.battery_percent,
        dev.low_battery,
        palette,
    );
    let accent = if dev.low_battery {
        palette.accent_danger
    } else if dev.connected {
        palette.accent_hud
    } else {
        palette.text_muted
    };

    let mut title_row = row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            text(dev.name.clone())
                .font(TextStyle::new(11.5, 620.0))
                .color(if dev.connected { palette.text_primary } else { palette.text_muted })
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .child(text(tag).font(TextStyle::new(10.0, 560.0)).color(palette.text_muted));
    if dev.low_battery {
        title_row = title_row.child(
            text(loc4(locale, "低电量", "低電量", "低電量", "Low"))
                .font(TextStyle::new(10.5, 640.0))
                .color(palette.accent_danger),
        );
    }

    row()
        .key(format!("island-wireless-card-{idx}"))
        .w_full()
        .px(4.0)
        .py(4.5)
        .gap(9.0)
        .radius(8.0)
        .hover(palette.card_subtle_bg)
        .center_y()
        .child(icon(device_icon(dev), 16.0).color(accent))
        .child(
            col().grow(1.0).shrink().min_w(0.0).gap(4.0).child(title_row).child(
                row().w_full().gap(7.0).center_y().child(bar).child(
                    text(pct_text)
                        .font(TextStyle::new(11.0, 640.0).features("'tnum' 1"))
                        .color(bar_color),
                ),
            ),
        )
        .child(render_wireless_pin_btn(dev, idx, palette, locale))
}

fn render_wireless_tab(s: &NanoIslandState, palette: &IslandPalette, locale: UiLocale) -> El {
    let list_data = &s.hub.devices.wireless_devices;
    if list_data.is_empty() {
        return render_empty_state(
            "island-wireless-empty",
            &MacIcon::HEADPHONES_BT,
            palette.accent_hud,
            loc4(
                locale,
                "暂未发现蓝牙或 2.4G 外设",
                "尚未偵測到藍牙或 2.4G 裝置",
                "暫未發現藍牙或 2.4G 裝置",
                "No wireless peripherals detected",
            ),
            palette,
        );
    }
    let mut list = col().key("island-wireless-list").w_full().gap(4.0);
    for (idx, dev) in list_data.iter().take(MAX_VISIBLE_DEVICES).enumerate() {
        if idx > 0 {
            list = list.child(render_divider(palette));
        }
        list = list.child(render_wireless_row(dev, idx, palette, locale));
    }
    list
}

fn render_proxy_row(
    proxy: &NetworkProxySummary,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let badge_color =
        if proxy.tun_active { palette.accent_network_down } else { palette.text_muted };
    let status_label = if proxy.tun_active {
        loc4(locale, "TUN 已启用", "TUN 已啟用", "TUN 已啟用", "TUN Active")
    } else {
        loc4(locale, "直连模式", "直連模式", "直連模式", "Direct")
    };
    let region = match (proxy.proxy_label.trim(), proxy.exit_region.trim()) {
        ("", "") => {
            loc4(locale, "本地网络出口", "本機網路出口", "本地網絡出口", "Local Network")
                .to_owned()
        }
        (lbl, "") => lbl.to_owned(),
        ("", reg) => reg.to_owned(),
        (lbl, reg) => format!("{lbl} · {reg}"),
    };
    let (latency_text, latency_color) = match proxy.latency_ms {
        Some(ms) if ms < 80 => (format!("{ms} ms"), palette.accent_network_down),
        Some(ms) if ms < 180 => (format!("{ms} ms"), palette.accent_warning),
        Some(ms) => (format!("{ms} ms"), palette.accent_danger),
        None => ("-- ms".to_owned(), palette.text_muted),
    };

    row()
        .key("island-devices-proxy-card")
        .w_full()
        .px(2.0)
        .py(4.0)
        .gap(7.0)
        .center_y()
        .child(icon(&MacIcon::GLOBE_CODEPAGE, 13.5).color(badge_color))
        .child(el().size(5.5, 5.5).radius(2.75).fill(badge_color))
        .child(text(status_label).font(TextStyle::new(11.0, 640.0)).color(badge_color))
        .child(
            text(region)
                .font(TextStyle::new(11.0, 520.0))
                .color(palette.text_primary)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .child(
            text(latency_text)
                .font(TextStyle::new(11.0, 640.0).features("'tnum' 1"))
                .color(latency_color),
        )
}

fn render_speed_cell(
    key: &'static str,
    label: &'static str,
    kbps: f32,
    accent: Color,
    palette: &IslandPalette,
) -> El {
    col()
        .key(key)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .px(4.0)
        .py(6.0)
        .gap(4.0)
        .child(text(label).font(TextStyle::new(11.0, 540.0)).color(palette.text_muted))
        .child(
            text(format_network_rate(kbps))
                .font(TextStyle::new(18.0, 700.0).features("'tnum' 1"))
                .color(accent),
        )
}

fn render_network_proxy_tab(s: &NanoIslandState, palette: &IslandPalette, locale: UiLocale) -> El {
    let down_kbps = if s.hub.perf.down_kbps > 0.0 {
        s.hub.perf.down_kbps
    } else {
        s.network.map_or(0.0, |n| n.down_kbps)
    };
    let up_kbps = if s.hub.perf.up_kbps > 0.0 {
        s.hub.perf.up_kbps
    } else {
        s.network.map_or(0.0, |n| n.up_kbps)
    };

    let down = render_speed_cell(
        "island-devices-net-down",
        loc4(locale, "实时下行", "即時下載", "即時下載", "Download"),
        down_kbps,
        palette.accent_network_down,
        palette,
    );
    let up = render_speed_cell(
        "island-devices-net-up",
        loc4(locale, "实时上行", "即時上傳", "即時上載", "Upload"),
        up_kbps,
        palette.accent_network_up,
        palette,
    );

    col()
        .key("island-devices-network-proxy")
        .w_full()
        .grow(1.0)
        .gap(6.0)
        .child(
            row()
                .w_full()
                .grow(1.0)
                .gap(12.0)
                .center_y()
                .child(down)
                .child(el().w(0.75).h(34.0).fill(palette.divider))
                .child(up),
        )
        .child(render_divider(palette))
        .child(render_proxy_row(&s.hub.perf.proxy, palette, locale))
}

/// Renders the NanoIsland v2 Bluetooth Peripherals & Live Network/Proxy page.
pub fn render_devices_im_page(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let locale = s.locale;
    let body = match s.hub.devices.active_subtab {
        1 => render_network_proxy_tab(s, palette, locale),
        _ => render_wireless_tab(s, palette, locale),
    };
    let scroll_body = col()
        .key(format!("island-devices-scroll-{}", s.hub.devices.active_subtab))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(body);
    col()
        .key("island-page-devices-im")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0)
        .child(render_header(s, palette, locale))
        .child(scroll_body)
}
