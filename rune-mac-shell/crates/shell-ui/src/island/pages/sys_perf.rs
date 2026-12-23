//! NanoIsland v3 Page 10: System Performance Liquid-Level Overview & Top Processes / Dev Ports.
//!
//! Pure declarative Rune UI bridged from `shell-sysmon` (zero inline `srgb_rgba`, zero `unsafe`).

use macos_kit::icons::MacIcon;
use rune::{Color, El, Icon, ScrollSpec, Spring, TextStyle, col, el, icon, row, spacer, text};
use shell_island_core::{
    IslandAction, ListeningPortEntry, SenseAction, SysPerfSnapshot, TopProcessEntry,
};

use crate::colors::IslandPalette;
use crate::i18n::UiLocale;
use crate::island::copy::loc4;
use crate::island::state::NanoIslandState;

use super::press_hub_action;

const MAX_VISIBLE_PROCS: usize = 8;
const MAX_VISIBLE_PORTS: usize = 8;

struct MetricCardSpec {
    key: &'static str,
    glyph: &'static Icon,
    title: &'static str,
    percent: f32,
    detail: String,
    accent: Color,
}

#[inline]
fn clamp_percent(pct: f32) -> f32 {
    if pct.is_finite() {
        pct.clamp(0.0, 100.0)
    } else {
        0.0
    }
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
    let ratio = if ratio_01.is_finite() {
        ratio_01.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut track = row()
        .key(key)
        .w_full()
        .h(4.0)
        .radius(2.0)
        .clip_rounded(2.0)
        .fill(track_color);
    if ratio >= 0.999 {
        track = track.child(
            el().grow(1.0)
                .h(4.0)
                .radius(2.0)
                .fill(fill_color)
                .motion(Spring::NONE),
        );
    } else if ratio > 0.005 {
        track = track
            .child(
                el().grow(ratio)
                    .h(4.0)
                    .radius(2.0)
                    .fill(fill_color)
                    .motion(Spring::NONE),
            )
            .child(el().grow(1.0 - ratio).h(4.0));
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
    let indicator = if active {
        el().w(16.0).h(2.0).radius(1.0).fill(palette.accent_hud)
    } else {
        el().w(16.0).h(2.0)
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
            SenseAction::SetPerfSubTab(target_tab),
        )))
        .child(
            text(label)
                .font(TextStyle::new(11.0, if active { 650.0 } else { 500.0 }))
                .color(if active {
                    palette.text_primary
                } else {
                    palette.text_secondary
                }),
        )
        .child(indicator)
}

fn render_header(s: &NanoIslandState, palette: &IslandPalette, locale: UiLocale) -> El {
    let tab = s.hub.perf.active_subtab;
    let monitor_label = loc4(
        locale,
        "打开 NanoMonitor",
        "開啟 NanoMonitor",
        "開啟 NanoMonitor",
        "Open NanoMonitor",
    );
    row()
        .key("island-perf-header")
        .w_full()
        .gap(4.0)
        .center_y()
        .child(render_subtab_chip(
            "island-perf-tab-overview",
            loc4(locale, "硬件总览", "硬體總覽", "硬件總覽", "Overview"),
            0,
            tab == 0,
            palette,
        ))
        .child(render_subtab_chip(
            "island-perf-tab-procs",
            loc4(locale, "进程/端口", "處理程序/連接埠", "進程/連接埠", "Procs/Ports"),
            1,
            tab == 1,
            palette,
        ))
        .child(spacer())
        .child(
            row()
                .key("island-perf-open-monitor")
                .role("button")
                .label(monitor_label)
                .h(22.0)
                .px(6.0)
                .gap(4.0)
                .radius(7.0)
                .hover(palette.pill_button_bg)
                .center_y()
                .hit()
                .on_press(press_hub_action(IslandAction::Sense(
                    SenseAction::OpenNanoMonitor,
                )))
                .child(icon(&MacIcon::CPU_PERF, 11.5).color(palette.accent_hud))
                .child(
                    text("Monitor")
                        .font(TextStyle::new(10.5, 580.0))
                        .color(palette.text_secondary),
                ),
        )
}

fn render_metric_cell(spec: MetricCardSpec, palette: &IslandPalette) -> El {
    let pct = clamp_percent(spec.percent);
    let tone = load_tone(pct, spec.accent, palette);
    let pct_text = format!("{:.0}%", pct.round());

    col()
        .key(spec.key)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .px(6.0)
        .py(5.0)
        .gap(4.5)
        .center_y()
        .child(
            row()
                .w_full()
                .gap(5.0)
                .center_y()
                .child(icon(spec.glyph, 12.5).color(tone))
                .child(
                    text(spec.title)
                        .font(TextStyle::new(11.0, 580.0))
                        .color(palette.text_secondary)
                        .truncate()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0),
                )
                .child(
                    text(pct_text)
                        .font(TextStyle::new(15.0, 720.0).features("'tnum' 1"))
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
                .font(TextStyle::new(10.0, 480.0).features("'tnum' 1"))
                .color(palette.text_muted)
                .truncate(),
        )
}

fn non_empty_or(raw: &str, fallback: &str) -> String {
    if raw.trim().is_empty() {
        fallback.to_owned()
    } else {
        raw.to_owned()
    }
}

fn render_overview_tab(perf: &SysPerfSnapshot, palette: &IslandPalette, locale: UiLocale) -> El {
    let cpu = render_metric_cell(
        MetricCardSpec {
            key: "island-perf-cpu",
            glyph: &MacIcon::CPU_CHIP,
            title: "CPU",
            percent: perf.cpu_percent,
            detail: loc4(locale, "处理器实时负载", "處理器即時負載", "處理器即時負載", "Processor load")
                .to_owned(),
            accent: palette.accent_hud,
        },
        palette,
    );
    let gpu = render_metric_cell(
        MetricCardSpec {
            key: "island-perf-gpu",
            glyph: &MacIcon::GPU_CARD,
            title: "GPU",
            percent: perf.gpu_percent,
            detail: non_empty_or(
                &perf.gpu_vram_text,
                loc4(locale, "显存就绪", "顯示記憶體就緒", "顯存就緒", "VRAM ready"),
            ),
            accent: palette.accent_daily,
        },
        palette,
    );
    let mem = render_metric_cell(
        MetricCardSpec {
            key: "island-perf-mem",
            glyph: &MacIcon::MEMORY_CHIP,
            title: loc4(locale, "内存", "記憶體", "記憶體", "Memory"),
            percent: perf.memory_percent,
            detail: non_empty_or(
                &perf.memory_text,
                loc4(locale, "物理内存", "實體記憶體", "實體記憶體", "System RAM"),
            ),
            accent: palette.accent_health,
        },
        palette,
    );
    let disk = render_metric_cell(
        MetricCardSpec {
            key: "island-perf-disk",
            glyph: &MacIcon::INTERNAL_DRIVE,
            title: loc4(locale, "磁盘", "磁碟", "磁碟", "Disk"),
            percent: perf.disk_percent,
            detail: non_empty_or(
                &perf.disk_io_text,
                loc4(locale, "读写空闲", "讀寫閒置", "讀寫空閒", "I/O idle"),
            ),
            accent: palette.accent_timer,
        },
        palette,
    );

    let sep = palette.divider.alpha(0.42);
    col()
        .key("island-perf-overview")
        .w_full()
        .grow(1.0)
        .gap(2.0)
        .child(
            row()
                .w_full()
                .grow(1.0)
                .gap(4.0)
                .child(cpu)
                .child(el().w(0.75).h_full().fill(sep))
                .child(gpu),
        )
        .child(el().w_full().h(0.75).fill(sep))
        .child(
            row()
                .w_full()
                .grow(1.0)
                .gap(4.0)
                .child(mem)
                .child(el().w(0.75).h_full().fill(sep))
                .child(disk),
        )
}

fn render_process_row(proc_entry: &TopProcessEntry, idx: usize, palette: &IslandPalette) -> El {
    let cpu = clamp_percent(proc_entry.cpu_percent);
    let cpu_color = load_tone(cpu, palette.accent_hud, palette);
    row()
        .key(format!("island-perf-proc-{idx}"))
        .w_full()
        .px(3.0)
        .py(3.5)
        .gap(6.0)
        .radius(6.0)
        .hover(palette.card_subtle_bg)
        .center_y()
        .child(
            text(proc_entry.name.clone())
                .font(TextStyle::new(11.0, 560.0))
                .color(palette.text_primary)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .child(
            text(format!("{cpu:.0}%"))
                .font(TextStyle::new(10.5, 640.0).features("'tnum' 1"))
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
    locale: UiLocale,
) -> El {
    let proto = if entry.protocol.trim().is_empty() {
        "TCP"
    } else {
        entry.protocol.trim()
    };
    let release_text = loc4(locale, "释放", "釋放", "釋放", "Free");
    row()
        .key(format!("island-perf-port-{idx}"))
        .w_full()
        .px(3.0)
        .py(3.0)
        .gap(5.0)
        .radius(6.0)
        .hover(palette.card_subtle_bg)
        .center_y()
        .child(
            text(format!("{proto} :{} {}", entry.port, entry.process_name))
                .font(TextStyle::new(10.5, 560.0).features("'tnum' 1"))
                .color(palette.text_primary)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .child(
            el().key(format!("island-perf-port-release-{idx}"))
                .role("button")
                .label(format!("{release_text} :{}", entry.port))
                .h(20.0)
                .px(5.0)
                .radius(6.0)
                .hover(palette.accent_danger.alpha(0.18))
                .center()
                .hit()
                .on_press(press_hub_action(IslandAction::Sense(
                    SenseAction::ReleaseDevPort {
                        pid: entry.pid,
                        port: entry.port,
                    },
                )))
                .child(
                    text(release_text)
                        .font(TextStyle::new(10.5, 620.0))
                        .color(palette.accent_danger),
                ),
        )
}

fn render_procs_ports_tab(perf: &SysPerfSnapshot, palette: &IslandPalette, locale: UiLocale) -> El {
    let mut procs_pane = col()
        .key("island-perf-procs-pane")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(4.0)
        .child(
            row()
                .w_full()
                .gap(4.0)
                .center_y()
                .child(icon(&MacIcon::CPU_CHIP, 11.5).color(palette.accent_hud))
                .child(
                    text(loc4(locale, "Top 进程", "Top 處理程序", "Top 進程", "Top Processes"))
                        .font(TextStyle::new(11.0, 620.0))
                        .color(palette.text_secondary),
                ),
        );
    if perf.top_processes.is_empty() {
        procs_pane = procs_pane.child(el().w_full().grow(1.0).center().child(
            text(loc4(locale, "暂无高载进程", "尚無高負載程序", "暫無高負載進程", "All quiet"))
                .font(TextStyle::new(10.5, 480.0))
                .color(palette.text_muted),
        ));
    } else {
        for (idx, p) in perf.top_processes.iter().take(MAX_VISIBLE_PROCS).enumerate() {
            procs_pane = procs_pane.child(render_process_row(p, idx, palette));
        }
    }

    let mut ports_pane = col()
        .key("island-perf-ports-pane")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(4.0)
        .child(
            row()
                .w_full()
                .gap(4.0)
                .center_y()
                .child(icon(&MacIcon::PORT_PLUG, 11.5).color(palette.accent_warning))
                .child(
                    text(loc4(locale, "开发监听端口", "開發監聽埠", "開發監聽埠", "Dev Ports"))
                        .font(TextStyle::new(11.0, 620.0))
                        .color(palette.text_secondary),
                ),
        );
    if perf.dev_ports.is_empty() {
        ports_pane = ports_pane.child(el().w_full().grow(1.0).center().child(
            text(loc4(locale, "暂无监听端口", "尚無監聽埠", "暫無監聽埠", "No dev ports"))
                .font(TextStyle::new(10.5, 480.0))
                .color(palette.text_muted),
        ));
    } else {
        for (idx, port) in perf.dev_ports.iter().take(MAX_VISIBLE_PORTS).enumerate() {
            ports_pane = ports_pane.child(render_port_row(port, idx, palette, locale));
        }
    }

    row()
        .key("island-perf-proc-port-tab")
        .w_full()
        .gap(10.0)
        .child(procs_pane)
        .child(el().w(0.75).h_full().fill(palette.divider))
        .child(ports_pane)
}

/// Renders the dedicated NanoIsland v3 System Performance page.
pub fn render_sys_perf_page(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let locale = s.locale;
    let body = match s.hub.perf.active_subtab {
        1 => col()
            .key("island-perf-scroll-1")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(render_procs_ports_tab(&s.hub.perf, palette, locale)),
        _ => render_overview_tab(&s.hub.perf, palette, locale),
    };

    col()
        .key("island-page-sys-perf")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0)
        .child(render_header(s, palette, locale))
        .child(body)
}
