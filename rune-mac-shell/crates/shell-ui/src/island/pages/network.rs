//! NanoIsland v3 Page 12: Dedicated Live Network & Proxy Telemetry Island.
//!
//! Displays large tabular download/upload throughput readouts, TUN/proxy exit state, and real RTT.

use macos_kit::icons::MacIcon;
use rune::{Color, El, TextStyle, col, el, icon, row, spacer, text};
use shell_island_core::{IslandAction, NetworkProxySummary, SenseAction};

use crate::colors::IslandPalette;
use crate::i18n::UiLocale;
use crate::island::copy::loc4;
use crate::island::state::{NanoIslandState, format_network_rate};

use super::press_hub_action;

fn render_top_bar(proxy: &NetworkProxySummary, palette: &IslandPalette, locale: UiLocale) -> El {
    let badge_color = if proxy.tun_active {
        palette.accent_network_down
    } else {
        palette.text_muted
    };
    let mode_text = if proxy.tun_active {
        loc4(locale, "TUN 代理中", "TUN 代理中", "TUN 代理中", "TUN Active")
    } else {
        loc4(locale, "直连模式", "直連模式", "直連模式", "Direct")
    };
    let refresh_lbl = loc4(locale, "测速刷新", "重新測速", "重新測速", "Refresh");

    row()
        .key("island-network-header")
        .w_full()
        .gap(5.0)
        .center_y()
        .child(icon(&MacIcon::SPEED_ARROW_UP_DOWN, 12.0).color(palette.accent_network_down))
        .child(
            text(loc4(
                locale,
                "网络与代理",
                "網路與代理",
                "網絡與代理",
                "Network & Proxy",
            ))
            .font(TextStyle::new(11.5, 650.0))
            .color(palette.text_primary),
        )
        .child(
            row()
                .px(6.0)
                .py(1.5)
                .gap(4.0)
                .radius(6.0)
                .fill(badge_color.alpha(0.16))
                .center_y()
                .child(el().size(5.0, 5.0).radius(2.5).fill(badge_color))
                .child(
                    text(mode_text)
                        .font(TextStyle::new(9.5, 640.0))
                        .color(badge_color),
                ),
        )
        .child(spacer())
        .child(
            row()
                .key("island-network-refresh")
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
                    SenseAction::RefreshNetworkProxy,
                )))
                .child(icon(&MacIcon::REFRESH, 11.0).color(palette.text_secondary))
                .child(
                    text(refresh_lbl)
                        .font(TextStyle::new(10.5, 560.0))
                        .color(palette.text_secondary),
                ),
        )
}

fn render_speed_card(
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
        .px(10.0)
        .py(9.0)
        .gap(5.0)
        .radius(12.0)
        .gradient(accent.alpha(0.06), accent.alpha(0.15))
        .border(0.75, accent.alpha(0.24))
        .child(
            text(label)
                .font(TextStyle::new(11.0, 560.0))
                .color(palette.text_secondary),
        )
        .child(
            text(format_network_rate(kbps))
                .font(TextStyle::new(20.0, 740.0).features("'tnum' 1"))
                .color(accent)
                .truncate(),
        )
}

fn render_proxy_footer(
    proxy: &NetworkProxySummary,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let badge_color = if proxy.tun_active {
        palette.accent_network_down
    } else {
        palette.text_muted
    };
    let region = match (proxy.proxy_label.trim(), proxy.exit_region.trim()) {
        ("", "") => loc4(
            locale,
            "本地网络出口",
            "本機網路出口",
            "本地網絡出口",
            "Local Network",
        )
        .to_owned(),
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
        .key("island-network-proxy-footer")
        .w_full()
        .px(8.0)
        .py(6.0)
        .gap(7.0)
        .radius(9.0)
        .fill(palette.card_subtle_bg)
        .center_y()
        .child(icon(&MacIcon::GLOBE_CODEPAGE, 13.0).color(badge_color))
        .child(
            text(region)
                .font(TextStyle::new(11.0, 560.0))
                .color(palette.text_primary)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .child(
            text(loc4(locale, "延迟", "延遲", "延遲", "RTT"))
                .font(TextStyle::new(10.0, 500.0))
                .color(palette.text_muted),
        )
        .child(
            text(latency_text)
                .font(TextStyle::new(11.5, 680.0).features("'tnum' 1"))
                .color(latency_color),
        )
}

/// Renders the dedicated NanoIsland v3 Live Network & Proxy page.
pub fn render_network_page(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let locale = s.locale;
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

    let speeds = row()
        .key("island-network-speed-cards")
        .w_full()
        .grow(1.0)
        .gap(10.0)
        .center_y()
        .child(render_speed_card(
            "island-network-down-card",
            loc4(locale, "实时下行", "即時下載", "即時下載", "Download"),
            down_kbps,
            palette.accent_network_down,
            palette,
        ))
        .child(render_speed_card(
            "island-network-up-card",
            loc4(locale, "实时上行", "即時上傳", "即時上載", "Upload"),
            up_kbps,
            palette.accent_network_up,
            palette,
        ));

    col()
        .key("island-page-network")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        .child(render_top_bar(&s.hub.perf.proxy, palette, locale))
        .child(speeds)
        .child(render_proxy_footer(&s.hub.perf.proxy, palette, locale))
}
