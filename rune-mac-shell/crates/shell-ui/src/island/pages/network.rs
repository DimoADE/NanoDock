//! NanoIsland v3 Page 12: Dedicated Live Network & Proxy Telemetry Island.
//!
//! Prioritizes core network & proxy context (Active Network, Proxy Mode, Live RTT, Exit IP & Geo)
//! in a frameless 2×2 grid with hairline dividers, plus a compact single-line live speed strip.

use macos_kit::MacTextStyleExt;
use macos_kit::icons::MacIcon;
use rune::{Color, El, Icon, TextStyle, col, el, icon, row, spacer, text};
use shell_island_core::{IslandAction, NetworkProxySummary, SenseAction};

use crate::colors::IslandPalette;
use crate::i18n::UiLocale;
use crate::island::copy::loc4;
use crate::island::state::{NanoIslandState, format_network_rate};

use super::press_hub_action;

fn proxy_mode_display(
    proxy: &NetworkProxySummary,
    palette: &IslandPalette,
    locale: UiLocale,
) -> (&'static str, Color) {
    if proxy.tun_active {
        let lower_reg = proxy.exit_region.to_ascii_lowercase();
        if proxy.exit_region.contains("系统代理")
            || proxy.exit_region.contains("系統代理")
            || lower_reg.contains("system")
        {
            (
                loc4(locale, "系统代理", "系統代理", "系統代理", "System Proxy"),
                palette.accent_hud,
            )
        } else {
            (
                loc4(locale, "TUN 代理中", "TUN 代理中", "TUN 代理中", "TUN Active"),
                palette.accent_network_down,
            )
        }
    } else {
        (
            loc4(locale, "直连模式", "直連模式", "直連模式", "Direct"),
            palette.text_muted,
        )
    }
}

fn resolved_network_name(proxy: &NetworkProxySummary, locale: UiLocale) -> String {
    if !proxy.network_name.trim().is_empty() {
        proxy.network_name.trim().to_owned()
    } else if !proxy.tun_active && !proxy.proxy_label.trim().is_empty() {
        proxy.proxy_label.trim().to_owned()
    } else {
        loc4(locale, "本地网络", "本機網路", "本地網絡", "Local Network").to_owned()
    }
}

fn render_top_bar(proxy: &NetworkProxySummary, palette: &IslandPalette, locale: UiLocale) -> El {
    let (mode_text, badge_color) = proxy_mode_display(proxy, palette, locale);
    let net_name = resolved_network_name(proxy, locale);
    let refresh_lbl = loc4(locale, "刷新", "重新整理", "重新整理", "Refresh");

    row()
        .key("island-network-header")
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            row()
                .key("island-network-mode-badge")
                .px(6.5)
                .py(2.0)
                .gap(4.0)
                .radius(6.0)
                .fill(badge_color.alpha(0.16))
                .center_y()
                .child(el().size(5.5, 5.5).radius(2.75).fill(badge_color))
                .child(
                    text(mode_text)
                        .font(TextStyle::new(10.0, 640.0))
                        .color(badge_color),
                ),
        )
        .child(
            text(net_name)
                .font(TextStyle::new(11.0, 560.0))
                .color(palette.text_secondary)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
        .child(spacer())
        .child(
            row()
                .key("island-network-refresh")
                .role("button")
                .label(loc4(locale, "测速刷新", "重新測速", "重新測速", "Refresh"))
                .h(21.0)
                .px(6.0)
                .gap(3.5)
                .radius(6.5)
                .hover(palette.pill_button_bg)
                .center_y()
                .hit()
                .on_press(press_hub_action(IslandAction::Sense(
                    SenseAction::RefreshNetworkProxy,
                )))
                .child(icon(&MacIcon::REFRESH, 10.5).color(palette.text_secondary))
                .child(
                    text(refresh_lbl)
                        .font(TextStyle::new(10.0, 560.0))
                        .color(palette.text_secondary),
                ),
        )
}

struct NetInfoCellSpec {
    key: &'static str,
    glyph: &'static Icon,
    icon_color: Color,
    label: &'static str,
    value: String,
    value_color: Color,
    value_size: f32,
    mono: bool,
    sub: String,
}

fn render_info_cell(spec: NetInfoCellSpec, palette: &IslandPalette) -> El {
    let mut val_style = TextStyle::new(spec.value_size, 680.0).tabular_nums();
    if spec.mono {
        val_style = val_style.mono();
    }
    let mut cell = col()
        .key(spec.key)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .px(6.0)
        .py(4.0)
        .gap(3.0)
        .center_y()
        .child(
            row()
                .w_full()
                .gap(4.5)
                .center_y()
                .child(icon(spec.glyph, 11.5).color(spec.icon_color))
                .child(
                    text(spec.label)
                        .font(TextStyle::new(10.0, 540.0))
                        .color(palette.text_muted)
                        .truncate(),
                ),
        )
        .child(
            text(spec.value)
                .font(val_style)
                .color(spec.value_color)
                .truncate(),
        );
    if !spec.sub.is_empty() {
        cell = cell.child(
            text(spec.sub)
                .font(TextStyle::new(10.0, 480.0))
                .color(palette.text_secondary)
                .truncate(),
        );
    }
    cell
}

fn latency_display(
    latency_ms: Option<u32>,
    palette: &IslandPalette,
    locale: UiLocale,
) -> (String, Color, String) {
    match latency_ms {
        Some(ms) if ms < 80 => (
            format!("{ms} ms"),
            palette.accent_network_down,
            loc4(locale, "极佳", "極佳", "極佳", "Excellent").to_owned(),
        ),
        Some(ms) if ms < 180 => (
            format!("{ms} ms"),
            palette.accent_warning,
            loc4(locale, "良好", "良好", "良好", "Fair").to_owned(),
        ),
        Some(ms) => (
            format!("{ms} ms"),
            palette.accent_danger,
            loc4(locale, "偏高", "偏高", "偏高", "High").to_owned(),
        ),
        None => (
            "-- ms".to_owned(),
            palette.text_muted,
            loc4(locale, "点击刷新测速", "點擊重新測速", "點擊重新測速", "Tap refresh").to_owned(),
        ),
    }
}

fn build_top_info_row(
    proxy: &NetworkProxySummary,
    palette: &IslandPalette,
    locale: UiLocale,
    sep: Color,
) -> El {
    let (mode_text, mode_color) = proxy_mode_display(proxy, palette, locale);
    let net_sub = if proxy.tun_active && !proxy.exit_region.trim().is_empty() {
        proxy.exit_region.trim().to_owned()
    } else if proxy.latency_ms.is_some() {
        loc4(locale, "在线已连接", "已連線", "已連線", "Connected").to_owned()
    } else {
        loc4(locale, "网络就绪", "網路就緒", "網絡就緒", "Network Ready").to_owned()
    };
    let proxy_sub = if !proxy.proxy_label.trim().is_empty() {
        proxy.proxy_label.trim().to_owned()
    } else if proxy.tun_active {
        loc4(locale, "虚拟网卡接管", "虛擬網卡接管", "虛擬網卡接管", "Tunnel Interface").to_owned()
    } else {
        loc4(locale, "系统默认出口", "系統預設出口", "系統預設出口", "Default Route").to_owned()
    };
    let c_net = render_info_cell(
        NetInfoCellSpec {
            key: "island-network-cell-net",
            glyph: &MacIcon::WIFI,
            icon_color: palette.accent_hud,
            label: loc4(locale, "当前网络", "目前網路", "目前網絡", "Network"),
            value: resolved_network_name(proxy, locale),
            value_color: palette.text_primary,
            value_size: 12.5,
            mono: false,
            sub: net_sub,
        },
        palette,
    );
    let c_proxy = render_info_cell(
        NetInfoCellSpec {
            key: "island-network-cell-proxy",
            glyph: &MacIcon::SHIELD_CHECK,
            icon_color: mode_color,
            label: loc4(locale, "代理状态", "代理狀態", "代理狀態", "Proxy"),
            value: mode_text.to_owned(),
            value_color: if proxy.tun_active {
                mode_color
            } else {
                palette.text_primary
            },
            value_size: 12.5,
            mono: false,
            sub: proxy_sub,
        },
        palette,
    );
    row()
        .w_full()
        .grow(1.0)
        .gap(4.0)
        .child(c_net)
        .child(el().w(0.75).h_full().fill(sep))
        .child(c_proxy)
}

fn build_bottom_info_row(
    proxy: &NetworkProxySummary,
    palette: &IslandPalette,
    locale: UiLocale,
    sep: Color,
) -> El {
    let (latency_text, latency_color, latency_sub) =
        latency_display(proxy.latency_ms, palette, locale);
    let ip_val = if proxy.public_ip.trim().is_empty() {
        "--".to_owned()
    } else {
        proxy.public_ip.trim().to_owned()
    };
    let ip_loc = if !proxy.ip_location.trim().is_empty() {
        proxy.ip_location.trim().to_owned()
    } else if !proxy.exit_region.trim().is_empty() {
        proxy.exit_region.trim().to_owned()
    } else {
        loc4(locale, "本地出口", "本機出口", "本地出口", "Local Exit").to_owned()
    };
    let c_rtt = render_info_cell(
        NetInfoCellSpec {
            key: "island-network-cell-rtt",
            glyph: &MacIcon::GAUGE_SPEED,
            icon_color: latency_color,
            label: loc4(locale, "实时延迟", "即時延遲", "即時延遲", "Latency"),
            value: latency_text,
            value_color: latency_color,
            value_size: 15.0,
            mono: true,
            sub: latency_sub,
        },
        palette,
    );
    let c_ip = render_info_cell(
        NetInfoCellSpec {
            key: "island-network-cell-ip",
            glyph: &MacIcon::GLOBE_CODEPAGE,
            icon_color: palette.accent_network_up,
            label: loc4(locale, "出口 IP 与位置", "出口 IP 與位置", "出口 IP 與位置", "Exit IP & Geo"),
            value: ip_val,
            value_color: palette.text_primary,
            value_size: 12.0,
            mono: true,
            sub: ip_loc,
        },
        palette,
    );
    row()
        .w_full()
        .grow(1.0)
        .gap(4.0)
        .child(c_rtt)
        .child(el().w(0.75).h_full().fill(sep))
        .child(c_ip)
}

fn render_core_info_grid(
    proxy: &NetworkProxySummary,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let sep = palette.divider.alpha(0.42);
    col()
        .key("island-network-info-grid")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(2.0)
        .child(build_top_info_row(proxy, palette, locale, sep))
        .child(el().w_full().h(0.75).fill(sep))
        .child(build_bottom_info_row(proxy, palette, locale, sep))
}

fn render_speed_strip(down_kbps: f32, up_kbps: f32, palette: &IslandPalette) -> El {
    row()
        .key("island-network-speed-strip")
        .w_full()
        .h(22.0)
        .px(4.0)
        .gap(8.0)
        .center()
        .child(icon(&MacIcon::SPEED_ARROW_UP_DOWN, 10.5).color(palette.text_muted))
        .child(
            text(format!("↓ {}", format_network_rate(down_kbps)))
                .font(TextStyle::new(11.0, 620.0).tabular_nums())
                .color(palette.accent_network_down),
        )
        .child(
            text("·")
                .font(TextStyle::new(11.0, 600.0))
                .color(palette.text_muted),
        )
        .child(
            text(format!("↑ {}", format_network_rate(up_kbps)))
                .font(TextStyle::new(11.0, 620.0).tabular_nums())
                .color(palette.accent_network_up),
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

    col()
        .key("island-page-network")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(5.0)
        .child(render_top_bar(&s.hub.perf.proxy, palette, locale))
        .child(render_core_info_grid(&s.hub.perf.proxy, palette, locale))
        .child(el().w_full().h(0.5).fill(palette.divider.alpha(0.42)))
        .child(render_speed_strip(down_kbps, up_kbps, palette))
}
