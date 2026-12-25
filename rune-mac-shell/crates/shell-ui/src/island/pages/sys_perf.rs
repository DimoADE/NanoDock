//! NanoIsland v3 Page 10: System Performance Overview (NanoMonitor-aligned borderless 2×2
//! hardware gauges & sparklines) and Top Processes / Dev Ports.
//!
//! Pure declarative Rune UI bridged from `shell-sysmon` (zero inline `srgb_rgba`, zero `unsafe`).

use macos_kit::icons::MacIcon;
use rune::{Color, El, ScrollSpec, TextStyle, col, el, icon, row, spacer, text};
use shell_island_core::{
    IslandAction, ListeningPortEntry, SenseAction, SysPerfSnapshot, TopProcessEntry,
};

use crate::charts::{
    DualSparklineSpec, SparklineStyle, render_dual_sparkline, render_segmented_pressure_bar,
    render_sparkline,
};
use crate::colors::{IslandPalette, MonitorPalette, monitor_palette};
use crate::i18n::UiLocale;
use crate::island::copy::loc4;
use crate::island::state::NanoIslandState;
use nano_core::{format_bytes, format_rate_bps};

#[inline]
fn format_percent(pct: f32) -> String {
    let clamped = if pct.is_finite() {
        pct.clamp(0.0, 999.9)
    } else {
        0.0
    };
    if clamped >= 99.5 {
        format!("{clamped:.0}%")
    } else {
        format!("{clamped:.1}%")
    }
}

use super::{press_hub_action, wheel_scroll_list};

const MAX_VISIBLE_PROCS: usize = 8;
const MAX_VISIBLE_PORTS: usize = 8;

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

fn format_temp_opt(temp: Option<f32>) -> String {
    match temp {
        Some(t) if t.is_finite() && t > 0.0 => format!("{t:.0}°C"),
        _ => "—".to_owned(),
    }
}

fn format_watts_opt(power: Option<f32>) -> String {
    match power {
        Some(w) if w.is_finite() && w >= 0.0 => format!("{w:.0} W"),
        _ => "—".to_owned(),
    }
}

fn format_ghz_opt(ghz: Option<f32>) -> String {
    match ghz {
        Some(f) if f.is_finite() && f > 0.0 => format!("{f:.2} GHz"),
        _ => "—".to_owned(),
    }
}

fn series_or_flat(series: &[f32], fallback: f32) -> Vec<f32> {
    if series.len() >= 2 {
        series.to_vec()
    } else {
        let v = if fallback.is_finite() {
            fallback.max(0.0)
        } else {
            0.0
        };
        vec![v, v]
    }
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

fn perf_item_header(
    title: &str,
    subtitle: &str,
    big_val: &str,
    right_sub: &str,
    accent: Color,
    palette: &IslandPalette,
) -> El {
    row()
        .w_full()
        .justify_between()
        .items_start()
        .gap(6.0)
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(1.0)
                .child(
                    row()
                        .gap(4.5)
                        .center_y()
                        .child(el().size(6.0, 6.0).radius(3.0).fill(accent).a11y_hidden())
                        .child(
                            text(title.to_owned())
                                .font(TextStyle::new(10.5, 650.0))
                                .color(palette.text_primary)
                                .truncate(),
                        ),
                )
                .child(
                    text(subtitle.to_owned())
                        .font(TextStyle::new(8.5, 480.0))
                        .color(palette.text_muted)
                        .truncate(),
                ),
        )
        .child(
            col()
                .items_end()
                .gap(1.0)
                .child(
                    text(big_val.to_owned())
                        .font(TextStyle::new(13.0, 720.0).features("'tnum' 1"))
                        .color(accent),
                )
                .child(
                    text(right_sub.to_owned())
                        .font(TextStyle::new(8.5, 500.0).features("'tnum' 1"))
                        .color(palette.text_secondary),
                ),
        )
}

fn perf_item_footer(left: &str, right: &str, left_col: Color, right_col: Color) -> El {
    row()
        .w_full()
        .justify_between()
        .center_y()
        .gap(6.0)
        .child(
            text(left.to_owned())
                .font(TextStyle::new(8.5, 480.0).features("'tnum' 1"))
                .color(left_col)
                .truncate()
                .shrink()
                .min_w(0.0),
        )
        .child(
            text(right.to_owned())
                .font(TextStyle::new(8.5, 620.0).features("'tnum' 1"))
                .color(right_col)
                .truncate(),
        )
}

fn render_cpu_unit(
    perf: &SysPerfSnapshot,
    palette: &IslandPalette,
    mpal: &MonitorPalette,
    locale: UiLocale,
    reduce_motion: bool,
) -> El {
    let topo = if perf.cpu_e_cores > 0 {
        format!("CPU · {}P + {}E", perf.cpu_p_cores, perf.cpu_e_cores)
    } else if perf.cpu_logical_cores > 0 {
        format!("CPU · {}", perf.cpu_logical_cores)
    } else if perf.cpu_p_cores > 0 {
        format!("CPU · {}", perf.cpu_p_cores)
    } else {
        "CPU".to_owned()
    };
    let model_line = if perf.cpu_model.trim().is_empty() {
        format_ghz_opt(perf.cpu_freq_ghz)
    } else if perf.cpu_freq_ghz.is_some() {
        format!("{} · {}", perf.cpu_model.trim(), format_ghz_opt(perf.cpu_freq_ghz))
    } else {
        perf.cpu_model.trim().to_owned()
    };
    let right_sub = format!(
        "{} · {}",
        format_temp_opt(perf.cpu_temp_c),
        format_watts_opt(perf.cpu_power_w)
    );
    let cpu_hist = series_or_flat(&perf.cpu_history, clamp_percent(perf.cpu_percent));
    let kernel_hist = series_or_flat(&perf.cpu_kernel_history, clamp_percent(perf.cpu_kernel_percent));
    let spark = render_dual_sparkline(
        "island-perf-cpu-spark",
        &cpu_hist,
        &kernel_hist,
        24.0,
        DualSparklineSpec::new(mpal.cpu_total, mpal.cpu_kernel)
            .grid(mpal.chart_grid, 2)
            .fixed_range(Some((0.0, 100.0)))
            .stroke_width(1.6)
            .reduce_motion(reduce_motion),
    );
    let peak_color = if perf.cpu_peak_core_percent >= 75.0 {
        mpal.cpu_bottleneck_amber
    } else {
        palette.text_secondary
    };
    let peak_prefix = if perf.cpu_e_cores == 0 || perf.cpu_peak_core_index < perf.cpu_p_cores {
        "P"
    } else {
        "E"
    };
    let kernel_lbl = loc4(locale, "内核", "核心", "核心", "Kernel");
    let peak_lbl = loc4(locale, "峰值核心", "峰值核心", "峰值核心", "Peak");

    col()
        .key("island-perf-cpu")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(3.0)
        .child(perf_item_header(
            &topo,
            &model_line,
            &format_percent(perf.cpu_percent),
            &right_sub,
            mpal.cpu_total,
            palette,
        ))
        .child(spark)
        .child(perf_item_footer(
            &format!("{kernel_lbl} {}", format_percent(perf.cpu_kernel_percent)),
            &format!(
                "{peak_lbl} {}{} {}",
                peak_prefix,
                perf.cpu_peak_core_index,
                format_percent(perf.cpu_peak_core_percent)
            ),
            palette.text_muted,
            peak_color,
        ))
}

fn render_memory_unit(
    perf: &SysPerfSnapshot,
    palette: &IslandPalette,
    mpal: &MonitorPalette,
    locale: UiLocale,
    reduce_motion: bool,
) -> El {
    let mem_lbl = loc4(locale, "内存", "記憶體", "記憶體", "Memory");
    let cached_lbl = loc4(locale, "缓存", "快取", "快取", "Cached");
    let comp_lbl = loc4(locale, "压缩", "壓縮", "壓縮", "Comp.");
    let commit_lbl = loc4(locale, "已提交", "已認可", "已提交", "Commit");

    let has_bytes = perf.mem_total_bytes > 0;
    let total = perf.mem_total_bytes.max(1) as f64;
    let used_pct = if has_bytes {
        (perf.mem_used_bytes as f64 / total * 100.0) as f32
    } else {
        clamp_percent(perf.memory_percent)
    };
    let used_f = if has_bytes {
        (perf.mem_used_bytes as f64 / total) as f32
    } else {
        (used_pct / 100.0).clamp(0.0, 1.0)
    };
    let cached_f = if has_bytes {
        (perf.mem_cached_bytes as f64 / total) as f32
    } else {
        0.0
    };
    let comp_f = if has_bytes {
        (perf.mem_compressed_bytes as f64 / total) as f32
    } else {
        0.0
    };

    let (pressure_lbl, pressure_col) = match perf.mem_pressure {
        1 => (
            loc4(locale, "警告", "警告", "警告", "Warning"),
            mpal.mem_pressure_amber,
        ),
        2 => (
            loc4(locale, "紧张", "吃緊", "緊張", "Critical"),
            mpal.mem_pressure_red,
        ),
        _ => (
            loc4(locale, "正常", "正常", "正常", "Normal"),
            mpal.mem_pressure_green,
        ),
    };
    let title = match perf.mem_speed_mhz {
        Some(mhz) if mhz > 0 => format!("{mem_lbl} · {mhz} MT/s"),
        _ => mem_lbl.to_owned(),
    };
    let subtitle = if has_bytes {
        format!(
            "{} / {} · {cached_lbl} {}",
            format_bytes(perf.mem_used_bytes),
            format_bytes(perf.mem_total_bytes),
            format_bytes(perf.mem_cached_bytes)
        )
    } else if !perf.memory_text.trim().is_empty() {
        perf.memory_text.clone()
    } else {
        loc4(locale, "物理内存", "實體記憶體", "實體記憶體", "System RAM").to_owned()
    };

    let mem_hist = series_or_flat(&perf.mem_history, used_pct);
    let spark = render_sparkline(
        "island-perf-mem-spark",
        &mem_hist,
        17.5,
        SparklineStyle::new(pressure_col)
            .grid(mpal.chart_grid, 2)
            .fixed_range(Some((0.0, 100.0)))
            .stroke_width(1.6)
            .reduce_motion(reduce_motion),
    );
    let seg_bar = render_segmented_pressure_bar(
        "island-perf-mem-bar",
        &[
            (used_f, pressure_col),
            (cached_f * 0.65, mpal.mem_cached),
            (comp_f.max(0.03), mpal.mem_compressed),
        ],
        4.5,
        mpal.chart_track,
    );
    let footer_left = if has_bytes {
        format!("{comp_lbl} {}", format_bytes(perf.mem_compressed_bytes))
    } else {
        format!("{mem_lbl} {used_pct:.0}%")
    };
    let footer_right = if perf.mem_commit_limit_bytes > 0 {
        format!(
            "{commit_lbl} {} / {}",
            format_bytes(perf.mem_committed_bytes),
            format_bytes(perf.mem_commit_limit_bytes)
        )
    } else {
        "—".to_owned()
    };

    col()
        .key("island-perf-mem")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(2.5)
        .child(perf_item_header(
            &title,
            &subtitle,
            &format!("{used_pct:.0}%"),
            pressure_lbl,
            pressure_col,
            palette,
        ))
        .child(spark)
        .child(seg_bar)
        .child(perf_item_footer(
            &footer_left,
            &footer_right,
            palette.text_muted,
            palette.text_muted,
        ))
}

fn render_gpu_unit(
    perf: &SysPerfSnapshot,
    palette: &IslandPalette,
    mpal: &MonitorPalette,
    locale: UiLocale,
    reduce_motion: bool,
) -> El {
    let title = if perf.gpu_name.trim().is_empty() {
        "GPU".to_owned()
    } else {
        format!("GPU · {}", perf.gpu_name.trim())
    };
    let subtitle = format!(
        "3D {:.0}% · Video {:.0}% · Copy {:.0}%",
        clamp_percent(perf.gpu_engine_3d_percent),
        clamp_percent(perf.gpu_engine_video_percent),
        clamp_percent(perf.gpu_engine_copy_percent),
    );
    let right_sub = format!(
        "{} · {}",
        format_temp_opt(perf.gpu_temp_c),
        format_watts_opt(perf.gpu_power_w)
    );
    let gpu_hist = series_or_flat(&perf.gpu_history, clamp_percent(perf.gpu_percent));
    let spark = render_sparkline(
        "island-perf-gpu-spark",
        &gpu_hist,
        24.0,
        SparklineStyle::new(mpal.gpu_primary)
            .grid(mpal.chart_grid, 2)
            .fixed_range(Some((0.0, 100.0)))
            .stroke_width(1.6)
            .reduce_motion(reduce_motion),
    );
    let vram_lbl = loc4(locale, "显存", "顯示記憶體", "顯存", "VRAM");
    let shared_lbl = loc4(locale, "共享", "共用", "共享", "Shared");
    let footer_left = if perf.gpu_vram_budget_bytes > 0 {
        format!(
            "{vram_lbl} {} / {}",
            format_bytes(perf.gpu_vram_used_bytes),
            format_bytes(perf.gpu_vram_budget_bytes)
        )
    } else if !perf.gpu_vram_text.trim().is_empty() {
        format!("{vram_lbl} {}", perf.gpu_vram_text.trim())
    } else {
        format!("{vram_lbl} —")
    };
    let footer_right = format!(
        "{shared_lbl} {}",
        format_bytes(perf.gpu_shared_vram_used_bytes)
    );

    col()
        .key("island-perf-gpu")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(3.0)
        .child(perf_item_header(
            &title,
            &subtitle,
            &format_percent(perf.gpu_percent),
            &right_sub,
            mpal.gpu_primary,
            palette,
        ))
        .child(spark)
        .child(perf_item_footer(
            &footer_left,
            &footer_right,
            palette.text_muted,
            palette.text_muted,
        ))
}

fn render_disk_unit(
    perf: &SysPerfSnapshot,
    palette: &IslandPalette,
    mpal: &MonitorPalette,
    locale: UiLocale,
    reduce_motion: bool,
) -> El {
    let disk_lbl = loc4(locale, "磁盘", "磁碟", "磁碟", "Disk");
    let active_lbl = loc4(locale, "活动", "使用中", "活動", "Active");
    let life_lbl = loc4(locale, "寿命", "壽命", "壽命", "Life");
    let ok_lbl = loc4(locale, "健康", "健康", "健康", "Healthy");
    let lat_lbl = loc4(locale, "延迟", "延遲", "延遲", "Latency");

    let total_bps = perf.disk_read_bps.saturating_add(perf.disk_write_bps);
    let title = if perf.disk_drive_count > 0 {
        format!("{disk_lbl} · {} NVMe", perf.disk_drive_count)
    } else {
        disk_lbl.to_owned()
    };
    let (subtitle, right_sub, latency_line) = if !perf.disk_primary_name.trim().is_empty() {
        let life = perf
            .disk_primary_wear_percent
            .map(|w| format!("{life_lbl} {}%", 100u8.saturating_sub(w)))
            .unwrap_or_else(|| ok_lbl.to_owned());
        (
            format!(
                "{} · {active_lbl} {:.0}%",
                perf.disk_primary_name.trim(),
                clamp_percent(perf.disk_primary_active_percent)
            ),
            format!("{} · {life}", format_temp_opt(perf.disk_primary_temp_c)),
            format!("{lat_lbl} {:.1} ms", perf.disk_primary_avg_latency_ms.max(0.0)),
        )
    } else {
        (
            format!(
                "{active_lbl} {:.0}%",
                clamp_percent(perf.disk_percent)
            ),
            ok_lbl.to_owned(),
            "—".to_owned(),
        )
    };
    let read_hist = series_or_flat(
        &perf.disk_read_history,
        (perf.disk_read_bps as f64 / (1024.0 * 1024.0)) as f32,
    );
    let write_hist = series_or_flat(
        &perf.disk_write_history,
        (perf.disk_write_bps as f64 / (1024.0 * 1024.0)) as f32,
    );
    let spark = render_dual_sparkline(
        "island-perf-disk-spark",
        &read_hist,
        &write_hist,
        24.0,
        DualSparklineSpec::new(mpal.disk_read, mpal.disk_write)
            .grid(mpal.chart_grid, 2)
            .stroke_width(1.6)
            .reduce_motion(reduce_motion),
    );
    let footer_left = if total_bps > 0 || perf.disk_io_text.trim().is_empty() {
        format!(
            "R {} · W {}",
            format_rate_bps(perf.disk_read_bps),
            format_rate_bps(perf.disk_write_bps)
        )
    } else {
        perf.disk_io_text.clone()
    };

    col()
        .key("island-perf-disk")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(3.0)
        .child(perf_item_header(
            &title,
            &subtitle,
            &format_rate_bps(total_bps),
            &right_sub,
            mpal.disk_write,
            palette,
        ))
        .child(spark)
        .child(perf_item_footer(
            &footer_left,
            &latency_line,
            palette.text_muted,
            palette.text_muted,
        ))
}

fn render_overview_tab(
    s: &NanoIslandState,
    perf: &SysPerfSnapshot,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let mpal = monitor_palette(s.effective_dark(), s.reduce_transparency);
    let rm = s.reduce_motion;

    let cpu = render_cpu_unit(perf, palette, &mpal, locale, rm);
    let mem = render_memory_unit(perf, palette, &mpal, locale, rm);
    let gpu = render_gpu_unit(perf, palette, &mpal, locale, rm);
    let disk = render_disk_unit(perf, palette, &mpal, locale, rm);

    col()
        .key("island-perf-overview")
        .w_full()
        .grow(1.0)
        .gap(8.0)
        .child(
            row()
                .key("island-perf-row-top")
                .w_full()
                .grow(1.0)
                .gap(12.0)
                .child(cpu)
                .child(mem),
        )
        .child(
            row()
                .key("island-perf-row-bottom")
                .w_full()
                .grow(1.0)
                .gap(12.0)
                .child(gpu)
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
            .hit()
            .on_wheel_handler(wheel_scroll_list("island-perf-scroll-1"))
            .child(render_procs_ports_tab(&s.hub.perf, palette, locale)),
        _ => render_overview_tab(s, &s.hub.perf, palette, locale),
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
