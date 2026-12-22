//! NanoIsland v2 Page: System Performance Overview, Top Processes, Dev Port Quick-Release,
//! and Live Network / TUN Proxy Telemetry (bridged directly from `shell-sysmon`).
//!
//! Pure declarative Rune UI (zero inline RGBA, Gate 20 compliant).

use std::time::Duration;

use macos_kit::icons::MacIcon;
use rune::{Color, El, Icon, Spring, TextStyle, Tx, col, el, icon, row, spacer, text};
use shell_island_core::{
    IslandAction, ListeningPortEntry, NetworkProxySummary, SenseAction, SysPerfSnapshot,
    TopProcessEntry,
};

use crate::colors::IslandPalette;
use crate::i18n::UiLocale;
use crate::island::state::{NanoIslandState, format_network_rate};

const MAX_VISIBLE_PROCS: usize = 3;
const MAX_VISIBLE_PORTS: usize = 3;

struct MetricCardSpec {
    key: &'static str,
    glyph: &'static Icon,
    title: &'static str,
    percent: f32,
    detail: String,
    accent: Color,
}

#[inline]
fn is_en(locale: UiLocale) -> bool {
    matches!(locale, UiLocale::EnUs)
}

#[inline]
fn clamp_percent(pct: f32) -> f32 {
    if pct.is_finite() { pct.clamp(0.0, 100.0) } else { 0.0 }
}

fn load_tone(pct: f32, normal: Color, palette: &IslandPalette) -> Color {
    if pct >= 85.0 {
        palette.accent_danger
    } else if pct >= 65.0 {
        palette.accent_warning
    } else {
        normal
    }
}

fn render_bar(key: String, ratio_01: f32, fill_color: Color, track_color: Color) -> El {
    let ratio = if ratio_01.is_finite() { ratio_01.clamp(0.0, 1.0) } else { 0.0 };
    let mut track = row()
        .key(key)
        .w_full()
        .h(3.5)
        .radius(1.75)
        .clip_rounded(1.75)
        .fill(track_color);

    if ratio >= 0.999 {
        track = track.child(
            el().grow(1.0).h(3.5).radius(1.75).fill(fill_color).motion(Spring::NONE),
        );
    } else if ratio > 0.005 {
        track = track
            .child(el().grow(ratio).h(3.5).radius(1.75).fill(fill_color).motion(Spring::NONE))
            .child(el().grow(1.0 - ratio).h(3.5));
    }
    track
}

fn render_subtab_chip(
    key: &'static str,
    label: &'static str,
    target_tab: u8,
    active: bool,
    palette: &IslandPalette,
) -> El {
    el().key(key)
        .role("tab")
        .label(label)
        .h(22.0)
        .px(7.5)
        .radius(11.0)
        .fill(if active { palette.chip_active_bg } else { palette.card_subtle_bg })
        .hover(palette.pill_button_hover)
        .center()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            state.dispatch_hub_action(IslandAction::Sense(SenseAction::SetPerfSubTab(target_tab)));
            tx.wake_after(Duration::ZERO);
        })
        .child(
            text(label)
                .font(TextStyle::new(11.0, if active { 640.0 } else { 520.0 }))
                .color(if active { palette.text_primary } else { palette.text_secondary }),
        )
}

fn render_header(s: &NanoIslandState, palette: &IslandPalette, en: bool) -> El {
    let tab = s.hub.perf.active_subtab;
    let monitor_label = if en { "Open NanoMonitor" } else { "打开 NanoMonitor" };
    row()
        .key("island-perf-header")
        .w_full()
        .gap(5.0)
        .center_y()
        .child(render_subtab_chip(
            "island-perf-tab-overview",
            if en { "Overview" } else { "总览" },
            0,
            tab == 0,
            palette,
        ))
        .child(render_subtab_chip(
            "island-perf-tab-procs",
            if en { "Procs/Ports" } else { "进程/端口" },
            1,
            tab == 1,
            palette,
        ))
        .child(render_subtab_chip(
            "island-perf-tab-net",
            if en { "Net/Proxy" } else { "网络/代理" },
            2,
            tab == 2,
            palette,
        ))
        .child(spacer())
        .child(
            row()
                .key("island-perf-open-monitor")
                .role("button")
                .label(monitor_label)
                .h(22.0)
                .px(7.0)
                .gap(4.0)
                .radius(11.0)
                .fill(palette.pill_button_bg)
                .hover(palette.pill_button_hover)
                .center_y()
                .hit()
                .on_press(|state: &mut NanoIslandState, tx: &mut Tx| {
                    state.dispatch_hub_action(IslandAction::Sense(SenseAction::OpenNanoMonitor));
                    tx.wake_after(Duration::ZERO);
                })
                .child(icon(&MacIcon::CPU_PERF, 11.5).color(palette.accent_hud))
                .child(text("Monitor").font(TextStyle::new(10.5, 580.0)).color(palette.text_primary)),
        )
}

fn render_metric_card(spec: MetricCardSpec, palette: &IslandPalette) -> El {
    let pct = clamp_percent(spec.percent);
    let tone = load_tone(pct, spec.accent, palette);
    let pct_text = format!("{:.0}%", pct.round());

    col()
        .key(spec.key)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .px(8.0)
        .py(6.0)
        .gap(3.5)
        .radius(11.0)
        .continuous_corners()
        .fill(palette.card_subtle_bg)
        .border(0.75, tone.alpha(0.24))
        .child(
            row()
                .w_full()
                .gap(5.0)
                .center_y()
                .child(icon(spec.glyph, 12.0).color(tone))
                .child(
                    text(spec.title)
                        .font(TextStyle::new(11.0, 560.0))
                        .color(palette.text_secondary)
                        .truncate()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0),
                )
                .child(
                    text(pct_text)
                        .font(TextStyle::new(12.5, 680.0).features("'tnum' 1"))
                        .color(tone),
                ),
        )
        .child(render_bar(
            format!("{}-bar", spec.key),
            pct / 100.0,
            tone,
            palette.progress_track,
        ))
        .child(
            text(spec.detail)
                .font(TextStyle::new(10.5, 480.0).features("'tnum' 1"))
                .color(palette.text_muted)
                .truncate(),
        )
}

fn render_overview_net_strip(perf: &SysPerfSnapshot, palette: &IslandPalette, en: bool) -> El {
    let mut strip = row()
        .key("island-perf-net-strip")
        .w_full()
        .h(22.0)
        .px(8.0)
        .gap(7.0)
        .radius(9.0)
        .fill(palette.card_subtle_bg)
        .center_y()
        .child(icon(&MacIcon::SPEED_ARROW_UP_DOWN, 11.5).color(palette.accent_network_down))
        .child(
            text(if en { "DN" } else { "下行" })
                .font(TextStyle::new(10.5, 520.0))
                .color(palette.text_muted),
        )
        .child(
            text(format_network_rate(perf.down_kbps))
                .font(TextStyle::new(11.0, 640.0).features("'tnum' 1"))
                .color(palette.accent_network_down),
        )
        .child(el().size(1.0, 10.0).fill(palette.divider))
        .child(
            text(if en { "UP" } else { "上行" })
                .font(TextStyle::new(10.5, 520.0))
                .color(palette.text_muted),
        )
        .child(
            text(format_network_rate(perf.up_kbps))
                .font(TextStyle::new(11.0, 640.0).features("'tnum' 1"))
                .color(palette.accent_network_up),
        )
        .child(spacer());

    if perf.proxy.tun_active {
        strip = strip.child(
            el().px(5.5).py(1.0).radius(6.0).fill(palette.accent_network_down.alpha(0.18)).child(
                text("TUN")
                    .font(TextStyle::new(10.5, 620.0))
                    .color(palette.accent_network_down),
            ),
        );
    }
    strip
}

fn non_empty_or(raw: &str, fallback: &str) -> String {
    if raw.trim().is_empty() { fallback.to_owned() } else { raw.to_owned() }
}

fn render_overview_tab(perf: &SysPerfSnapshot, palette: &IslandPalette, en: bool) -> El {
    let cpu_card = render_metric_card(
        MetricCardSpec {
            key: "island-perf-cpu",
            glyph: &MacIcon::CPU_CHIP,
            title: "CPU",
            percent: perf.cpu_percent,
            detail: if en { "Processor load" } else { "处理器实时负载" }.to_owned(),
            accent: palette.accent_hud,
        },
        palette,
    );
    let gpu_card = render_metric_card(
        MetricCardSpec {
            key: "island-perf-gpu",
            glyph: &MacIcon::GPU_CARD,
            title: "GPU",
            percent: perf.gpu_percent,
            detail: non_empty_or(&perf.gpu_vram_text, if en { "VRAM ready" } else { "显存就绪" }),
            accent: palette.accent_daily,
        },
        palette,
    );
    let mem_card = render_metric_card(
        MetricCardSpec {
            key: "island-perf-mem",
            glyph: &MacIcon::MEMORY_CHIP,
            title: if en { "Memory" } else { "内存" },
            percent: perf.memory_percent,
            detail: non_empty_or(&perf.memory_text, if en { "System RAM" } else { "物理内存" }),
            accent: palette.accent_health,
        },
        palette,
    );
    let disk_card = render_metric_card(
        MetricCardSpec {
            key: "island-perf-disk",
            glyph: &MacIcon::INTERNAL_DRIVE,
            title: if en { "Disk" } else { "磁盘" },
            percent: perf.disk_percent,
            detail: non_empty_or(&perf.disk_io_text, if en { "I/O idle" } else { "读写空闲" }),
            accent: palette.accent_timer,
        },
        palette,
    );

    col()
        .key("island-perf-overview")
        .w_full()
        .grow(1.0)
        .gap(5.0)
        .child(row().w_full().grow(1.0).gap(6.0).child(cpu_card).child(gpu_card))
        .child(row().w_full().grow(1.0).gap(6.0).child(mem_card).child(disk_card))
        .child(render_overview_net_strip(perf, palette, en))
}

fn render_process_row(proc_entry: &TopProcessEntry, idx: usize, palette: &IslandPalette) -> El {
    let cpu = clamp_percent(proc_entry.cpu_percent);
    let cpu_color = load_tone(cpu, palette.accent_hud, palette);

    row()
        .key(format!("island-perf-proc-{idx}"))
        .w_full()
        .px(6.0)
        .py(4.0)
        .gap(5.0)
        .radius(8.0)
        .fill(palette.pill_button_bg)
        .center_y()
        .child(
            text(proc_entry.name.clone())
                .font(TextStyle::new(11.0, 580.0))
                .color(palette.text_primary)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .child(
            text(format!("{cpu:.0}%"))
                .font(TextStyle::new(10.5, 620.0).features("'tnum' 1"))
                .color(cpu_color),
        )
        .child(
            text(format!("{}M", proc_entry.memory_mb))
                .font(TextStyle::new(10.5, 500.0).features("'tnum' 1"))
                .color(palette.text_muted),
        )
}

fn render_port_row(
    entry: &ListeningPortEntry,
    idx: usize,
    palette: &IslandPalette,
    en: bool,
) -> El {
    let pid = entry.pid;
    let port = entry.port;
    let proto = if entry.protocol.trim().is_empty() { "TCP" } else { entry.protocol.trim() };
    let release_text = if en { "Free" } else { "释放" };

    row()
        .key(format!("island-perf-port-{idx}"))
        .w_full()
        .px(6.0)
        .py(3.5)
        .gap(5.0)
        .radius(8.0)
        .fill(palette.pill_button_bg)
        .center_y()
        .child(
            text(format!("{proto} :{port} {}", entry.process_name))
                .font(TextStyle::new(10.5, 580.0).features("'tnum' 1"))
                .color(palette.text_primary)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .child(
            el().key(format!("island-perf-port-release-{idx}"))
                .role("button")
                .label(format!("{release_text} :{port}"))
                .h(20.0)
                .px(6.0)
                .radius(6.0)
                .fill(palette.accent_danger.alpha(0.18))
                .hover(palette.accent_danger.alpha(0.32))
                .center()
                .hit()
                .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
                    state.dispatch_hub_action(IslandAction::Sense(SenseAction::ReleaseDevPort {
                        pid,
                        port,
                    }));
                    tx.wake_after(Duration::ZERO);
                })
                .child(
                    text(release_text)
                        .font(TextStyle::new(10.5, 620.0))
                        .color(palette.accent_danger),
                ),
        )
}

fn render_procs_pane(procs: &[TopProcessEntry], palette: &IslandPalette, en: bool) -> El {
    let mut pane = col()
        .key("island-perf-procs-pane")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .padding(7.0)
        .gap(4.0)
        .radius(11.0)
        .continuous_corners()
        .fill(palette.card_subtle_bg)
        .child(
            row()
                .w_full()
                .gap(4.0)
                .center_y()
                .child(icon(&MacIcon::CPU_CHIP, 11.5).color(palette.accent_hud))
                .child(
                    text(if en { "Top Processes" } else { "Top 3 进程" })
                        .font(TextStyle::new(11.0, 620.0))
                        .color(palette.text_secondary),
                ),
        );

    if procs.is_empty() {
        pane = pane.child(el().w_full().grow(1.0).center().child(
            text(if en { "All quiet" } else { "暂无高载进程" })
                .font(TextStyle::new(10.5, 480.0))
                .color(palette.text_muted),
        ));
    } else {
        for (idx, p) in procs.iter().take(MAX_VISIBLE_PROCS).enumerate() {
            pane = pane.child(render_process_row(p, idx, palette));
        }
    }
    pane
}

fn render_ports_pane(ports: &[ListeningPortEntry], palette: &IslandPalette, en: bool) -> El {
    let mut pane = col()
        .key("island-perf-ports-pane")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .padding(7.0)
        .gap(4.0)
        .radius(11.0)
        .continuous_corners()
        .fill(palette.card_subtle_bg)
        .child(
            row()
                .w_full()
                .gap(4.0)
                .center_y()
                .child(icon(&MacIcon::PORT_PLUG, 11.5).color(palette.accent_warning))
                .child(
                    text(if en { "Dev Ports" } else { "开发监听端口" })
                        .font(TextStyle::new(11.0, 620.0))
                        .color(palette.text_secondary),
                ),
        );

    if ports.is_empty() {
        pane = pane.child(el().w_full().grow(1.0).center().child(
            text(if en { "No dev ports" } else { "暂无监听端口" })
                .font(TextStyle::new(10.5, 480.0))
                .color(palette.text_muted),
        ));
    } else {
        for (idx, port) in ports.iter().take(MAX_VISIBLE_PORTS).enumerate() {
            pane = pane.child(render_port_row(port, idx, palette, en));
        }
    }
    pane
}

fn render_proxy_card(proxy: &NetworkProxySummary, palette: &IslandPalette, en: bool) -> El {
    let badge_color = if proxy.tun_active { palette.accent_network_down } else { palette.text_muted };
    let status_label = if proxy.tun_active {
        if en { "TUN Active" } else { "TUN 已启用" }
    } else if en {
        "Direct"
    } else {
        "直连模式"
    };
    let region = match (proxy.proxy_label.trim(), proxy.exit_region.trim()) {
        ("", "") => if en { "Local Network" } else { "本地网络出口" }.to_owned(),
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
        .key("island-perf-proxy-card")
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(8.0)
        .radius(12.0)
        .continuous_corners()
        .fill(palette.card_subtle_bg)
        .border(0.75, badge_color.alpha(0.32))
        .center_y()
        .child(icon(&MacIcon::GLOBE_CODEPAGE, 14.0).color(badge_color))
        .child(
            el().px(6.5).py(2.0).radius(7.0).fill(badge_color.alpha(0.18)).child(
                text(status_label).font(TextStyle::new(10.5, 640.0)).color(badge_color),
            ),
        )
        .child(
            text(region)
                .font(TextStyle::new(11.0, 540.0))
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

fn render_speed_tile(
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
        .padding(10.0)
        .gap(4.0)
        .radius(12.0)
        .continuous_corners()
        .fill(palette.card_subtle_bg)
        .border(0.75, accent.alpha(0.26))
        .child(text(label).font(TextStyle::new(11.0, 540.0)).color(palette.text_muted))
        .child(
            text(format_network_rate(kbps))
                .font(TextStyle::new(16.0, 680.0).features("'tnum' 1"))
                .color(accent),
        )
}

fn render_network_proxy_tab(perf: &SysPerfSnapshot, palette: &IslandPalette, en: bool) -> El {
    let down = render_speed_tile(
        "island-perf-net-down",
        if en { "Download" } else { "实时下行" },
        perf.down_kbps,
        palette.accent_network_down,
        palette,
    );
    let up = render_speed_tile(
        "island-perf-net-up",
        if en { "Upload" } else { "实时上行" },
        perf.up_kbps,
        palette.accent_network_up,
        palette,
    );

    col()
        .key("island-perf-network-proxy")
        .w_full()
        .grow(1.0)
        .gap(7.0)
        .child(row().w_full().grow(1.0).gap(7.0).child(down).child(up))
        .child(render_proxy_card(&perf.proxy, palette, en))
}

/// Renders the NanoIsland v2 System Performance, Processes/Dev-Ports & Network/Proxy page.
pub fn render_sys_perf_page(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let en = is_en(s.locale);
    let body = match s.hub.perf.active_subtab {
        1 => row()
            .key("island-perf-proc-port-tab")
            .w_full()
            .grow(1.0)
            .gap(6.0)
            .child(render_procs_pane(&s.hub.perf.top_processes, palette, en))
            .child(render_ports_pane(&s.hub.perf.dev_ports, palette, en)),
        2 => render_network_proxy_tab(&s.hub.perf, palette, en),
        _ => render_overview_tab(&s.hub.perf, palette, en),
    };

    col()
        .key("island-page-sys-perf")
        .w_full()
        .h_full()
        .grow(1.0)
        .gap(7.0)
        .child(render_header(s, palette, en))
        .child(body)
}
