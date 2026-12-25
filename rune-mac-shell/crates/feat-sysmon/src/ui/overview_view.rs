//! Pure hardware telemetry Overview page (`MonitorTab::Overview`).
//!
//! Renders a zero-process-table Liquid Glass hardware dashboard with a top system summary strip
//! and five clickable hardware cards (CPU, Memory, GPU, Disk, and full-width Network) that drill
//! directly into their dedicated hardware device tabs.

use macos_kit::MacTheme;
use macos_kit::containers::MacScrollArea;
use macos_kit::tokens::glass::ScrollEdgeStyle;
use macos_kit::tokens::typography::{MacTextRole, MacTypography};
use rune::{Color, El, col, el, row, text};

use shell_ui::charts::{
    DualSparklineSpec, SparklineStyle, render_dual_sparkline, render_segmented_pressure_bar,
    render_sparkline,
};
use shell_ui::colors::{MonitorPalette, monitor_palette};

use super::format::{
    format_bytes, format_ghz_opt, format_grouped_u64, format_percent, format_rate_bps,
    format_temp_opt, format_uptime, format_watts_opt,
};
use super::model::{MonitorMemoryPressure, MonitorTab};
use super::state::NanoMonitorState;
use super::strings::MonitorLabel;

pub(super) fn build_overview_view(s: &NanoMonitorState, theme: &MacTheme) -> El {
    let pal = monitor_palette(s.dark, s.reduce_transparency);
    let banner = build_summary_banner(s, &pal, theme);

    let row_top = row()
        .key("monitor-ov-row-top")
        .w_full()
        .gap(12.0)
        .child(build_cpu_card(s, &pal, theme))
        .child(build_memory_card(s, &pal, theme));

    let row_mid = row()
        .key("monitor-ov-row-mid")
        .w_full()
        .gap(12.0)
        .child(build_gpu_card(s, &pal, theme))
        .child(build_disk_card(s, &pal, theme));

    let net_card = build_network_card(s, &pal, theme);

    let body = col()
        .key("monitor-overview-content")
        .w_full()
        .padding(14.0)
        .gap(12.0)
        .child(banner)
        .child(row_top)
        .child(row_mid)
        .child(net_card);

    MacScrollArea::new("monitor-overview-scroll", body)
        .edge_style(ScrollEdgeStyle::Soft)
        .grow(1.0)
        .build(theme)
}

fn build_summary_banner(s: &NanoMonitorState, pal: &MonitorPalette, theme: &MacTheme) -> El {
    let locale = s.locale;
    let m = &s.metrics;
    let total_w = m.total_power_w.or(match (m.cpu_power_w, m.gpu_power_w) {
        (Some(c), Some(g)) => Some(c + g),
        (Some(c), None) => Some(c),
        (None, Some(g)) => Some(g),
        (None, None) => None,
    });

    let mut stats = row()
        .gap(14.0)
        .center_y()
        .flex_wrap()
        .child(banner_stat(
            MonitorLabel::SummaryProcesses.text(locale),
            format_grouped_u64(u64::from(m.process_count)),
            pal,
        ))
        .child(banner_stat(
            MonitorLabel::SummaryThreads.text(locale),
            format_grouped_u64(u64::from(m.thread_count)),
            pal,
        ))
        .child(banner_stat(
            MonitorLabel::SummaryHandles.text(locale),
            format_grouped_u64(u64::from(m.handle_count)),
            pal,
        ))
        .child(banner_stat(
            MonitorLabel::SummaryUptime.text(locale),
            format_uptime(m.uptime_secs, locale),
            pal,
        ));
    if total_w.is_some() {
        stats = stats.child(banner_stat(
            MonitorLabel::SummaryTotalPower.text(locale),
            format_watts_opt(total_w),
            pal,
        ));
    }

    row()
        .key("monitor-overview-banner")
        .w_full()
        .px(14.0)
        .py(11.0)
        .gap(12.0)
        .flex_wrap()
        .justify_between()
        .center_y()
        .radius(12.0)
        .continuous_corners()
        .fill(pal.card_fill)
        .border(theme.hairline_dip(), pal.card_border)
        .child(
            col()
                .gap(2.0)
                .child(
                    text(MonitorLabel::OverviewBannerTitle.text(locale))
                        .font(MacTypography::single_line(MacTextRole::Subheadline, true))
                        .color(pal.text_primary),
                )
                .child(
                    text(MonitorLabel::OverviewBannerSubtitle.text(locale))
                        .font(MacTypography::single_line(MacTextRole::Caption2, false))
                        .color(pal.text_tertiary),
                ),
        )
        .child(stats)
}

fn build_cpu_card(s: &NanoMonitorState, pal: &MonitorPalette, theme: &MacTheme) -> El {
    let locale = s.locale;
    let m = &s.metrics;
    let topo = if m.e_core_count > 0 {
        format!("CPU · {}P + {}E", m.p_core_count, m.e_core_count)
    } else {
        format!("CPU · {}", m.cores.len().max(m.p_core_count as usize))
    };
    let model_line = if m.cpu_model.is_empty() {
        format_ghz_opt(m.cpu_freq_ghz)
    } else if m.cpu_freq_ghz.is_some() {
        format!("{} · {}", m.cpu_model, format_ghz_opt(m.cpu_freq_ghz))
    } else {
        m.cpu_model.clone()
    };
    let right_sub = format!(
        "{} · {}",
        format_temp_opt(m.cpu_temp_c),
        format_watts_opt(m.cpu_power_w)
    );
    let spark = render_dual_sparkline(
        "monitor-ov-cpu-spark",
        &m.cpu_history,
        &m.cpu_kernel_history,
        56.0,
        DualSparklineSpec::new(pal.cpu_total, pal.cpu_kernel)
            .grid(pal.chart_grid, 2)
            .fixed_range(Some((0.0, 100.0)))
            .reduce_motion(s.reduce_motion),
    );
    let peak_color = if m.peak_core_percent >= 75.0 {
        pal.cpu_bottleneck_amber
    } else {
        pal.text_secondary
    };
    let peak_prefix = if m.peak_core_index < m.p_core_count {
        "P"
    } else {
        "E"
    };

    clickable_card("monitor-ov-card-cpu", MonitorTab::Cpu, pal, theme)
        .child(card_header(
            &topo,
            &model_line,
            &format_percent(m.cpu_total_percent),
            &right_sub,
            pal.cpu_total,
            pal,
        ))
        .child(spark)
        .child(card_footer(
            &format!(
                "{} {}",
                MonitorLabel::CardCpuKernel.text(locale),
                format_percent(m.cpu_kernel_percent)
            ),
            &format!(
                "{} {}{} {}",
                MonitorLabel::CardPeakCore.text(locale),
                peak_prefix,
                m.peak_core_index,
                format_percent(m.peak_core_percent)
            ),
            pal.text_tertiary,
            peak_color,
        ))
}

fn build_memory_card(s: &NanoMonitorState, pal: &MonitorPalette, theme: &MacTheme) -> El {
    let locale = s.locale;
    let m = &s.metrics;
    let total = m.mem_total_bytes.max(1) as f64;
    let used_pct = (m.mem_used_bytes as f64 / total * 100.0) as f32;
    let used_f = (m.mem_used_bytes as f64 / total) as f32;
    let cached_f = (m.mem_cached_bytes as f64 / total) as f32;
    let comp_f = (m.mem_compressed_bytes as f64 / total) as f32;

    let (pressure_lbl, pressure_col) = match m.mem_pressure {
        MonitorMemoryPressure::Normal => (MonitorLabel::PressureNormal.text(locale), pal.mem_pressure_green),
        MonitorMemoryPressure::Warning => (MonitorLabel::PressureWarning.text(locale), pal.mem_pressure_amber),
        MonitorMemoryPressure::Critical => (MonitorLabel::PressureCritical.text(locale), pal.mem_pressure_red),
    };
    let title = match m.mem_speed_mhz {
        Some(mhz) if mhz > 0 => format!("{} · {} MT/s", MonitorLabel::TabMemory.text(locale), mhz),
        _ => MonitorLabel::TabMemory.text(locale).to_owned(),
    };
    let subtitle = format!(
        "{} / {} · {} {}",
        format_bytes(m.mem_used_bytes),
        format_bytes(m.mem_total_bytes),
        MonitorLabel::CardMemCached.text(locale),
        format_bytes(m.mem_cached_bytes)
    );

    let spark = render_sparkline(
        "monitor-ov-mem-spark",
        &m.mem_history,
        42.0,
        SparklineStyle::new(pressure_col)
            .grid(pal.chart_grid, 2)
            .fixed_range(Some((0.0, 100.0)))
            .reduce_motion(s.reduce_motion),
    );
    let seg_bar = render_segmented_pressure_bar(
        "monitor-ov-mem-bar",
        &[
            (used_f, pressure_col),
            (cached_f * 0.65, pal.mem_cached),
            (comp_f.max(0.03), pal.mem_compressed),
        ],
        7.0,
        pal.chart_track,
    );

    clickable_card("monitor-ov-card-memory", MonitorTab::Memory, pal, theme)
        .child(card_header(
            &title,
            &subtitle,
            &format!("{used_pct:.0}%"),
            pressure_lbl,
            pressure_col,
            pal,
        ))
        .child(spark)
        .child(seg_bar)
        .child(card_footer(
            &format!(
                "{} {} · {} {}",
                MonitorLabel::DetailCompressedMemory.text(locale),
                format_bytes(m.mem_compressed_bytes),
                MonitorLabel::CardMemCached.text(locale),
                format_bytes(m.mem_cached_bytes)
            ),
            &format!(
                "{} {} / {}",
                MonitorLabel::CardMemCommitted.text(locale),
                format_bytes(m.mem_committed_bytes),
                format_bytes(m.mem_commit_limit_bytes)
            ),
            pal.text_tertiary,
            pal.text_tertiary,
        ))
}

fn build_gpu_card(s: &NanoMonitorState, pal: &MonitorPalette, theme: &MacTheme) -> El {
    let locale = s.locale;
    let m = &s.metrics;
    let title = if m.gpu_name.is_empty() {
        MonitorLabel::CardGpuTitle.text(locale).to_owned()
    } else {
        format!("GPU · {}", m.gpu_name)
    };
    let subtitle = format!(
        "3D {:.0}% · Video {:.0}% · Copy {:.0}%",
        m.gpu_engine_3d_percent.clamp(0.0, 100.0),
        m.gpu_engine_video_percent.clamp(0.0, 100.0),
        m.gpu_engine_copy_percent.clamp(0.0, 100.0),
    );
    let right_sub = format!(
        "{} · {}",
        format_temp_opt(m.gpu_temp_c),
        format_watts_opt(m.gpu_power_w)
    );
    let spark = render_sparkline(
        "monitor-ov-gpu-spark",
        &m.gpu_history,
        56.0,
        SparklineStyle::new(pal.gpu_primary)
            .grid(pal.chart_grid, 2)
            .fixed_range(Some((0.0, 100.0)))
            .reduce_motion(s.reduce_motion),
    );

    clickable_card("monitor-ov-card-gpu", MonitorTab::Gpu, pal, theme)
        .child(card_header(
            &title,
            &subtitle,
            &format_percent(m.gpu_percent),
            &right_sub,
            pal.gpu_primary,
            pal,
        ))
        .child(spark)
        .child(card_footer(
            &format!(
                "{} {} / {}",
                MonitorLabel::CardGpuVram.text(locale),
                format_bytes(m.gpu_vram_used_bytes),
                format_bytes(m.gpu_vram_budget_bytes)
            ),
            &format!(
                "{} {}",
                MonitorLabel::DrawerGpuSharedVram.text(locale),
                format_bytes(m.gpu_shared_vram_used_bytes)
            ),
            pal.text_tertiary,
            pal.text_tertiary,
        ))
}

fn build_disk_card(s: &NanoMonitorState, pal: &MonitorPalette, theme: &MacTheme) -> El {
    let locale = s.locale;
    let m = &s.metrics;
    let total_bps = m.disk_read_bps.saturating_add(m.disk_write_bps);
    let drive_count = m.disk_health.len();
    let title = if drive_count > 0 {
        format!("{} · {} NVMe", MonitorLabel::TabDisk.text(locale), drive_count)
    } else {
        MonitorLabel::CardDiskTitle.text(locale).to_owned()
    };
    let (subtitle, right_sub, latency_line) = if let Some(first) = m.disk_health.first() {
        let life = first
            .wear_percent
            .map(|w| format!("{} {}%", MonitorLabel::DrawerDiskLifeLeft.text(locale), 100u8.saturating_sub(w)))
            .unwrap_or_else(|| MonitorLabel::CardDiskHealthOk.text(locale).to_owned());
        (
            format!(
                "{} · {} {:.0}%",
                first.device_name,
                MonitorLabel::DrawerDiskActive.text(locale),
                first.active_percent.clamp(0.0, 100.0)
            ),
            format!("{} · {life}", format_temp_opt(first.temperature_c)),
            format!(
                "{} {:.1} ms",
                MonitorLabel::DetailAvgLatency.text(locale),
                first.avg_latency_ms.max(0.0)
            ),
        )
    } else {
        (
            MonitorLabel::CardDiskSmartAdminHint.text(locale).to_owned(),
            "—".to_owned(),
            "—".to_owned(),
        )
    };
    let spark = render_dual_sparkline(
        "monitor-ov-disk-spark",
        &m.disk_read_history,
        &m.disk_write_history,
        56.0,
        DualSparklineSpec::new(pal.disk_read, pal.disk_write)
            .grid(pal.chart_grid, 2)
            .reduce_motion(s.reduce_motion),
    );

    clickable_card("monitor-ov-card-disk", MonitorTab::Disk, pal, theme)
        .child(card_header(
            &title,
            &subtitle,
            &format_rate_bps(total_bps),
            &right_sub,
            pal.disk_write,
            pal,
        ))
        .child(spark)
        .child(card_footer(
            &format!(
                "R {} · W {}",
                format_rate_bps(m.disk_read_bps),
                format_rate_bps(m.disk_write_bps)
            ),
            &latency_line,
            pal.text_tertiary,
            pal.text_tertiary,
        ))
}

fn build_network_card(s: &NanoMonitorState, pal: &MonitorPalette, theme: &MacTheme) -> El {
    let locale = s.locale;
    let m = &s.metrics;
    let primary_nic = m.nics.iter().find(|n| n.connected).or_else(|| m.nics.first());
    let (title, subtitle, totals_line) = if let Some(nic) = primary_nic {
        (
            format!("{} · {}", MonitorLabel::TabNetwork.text(locale), nic.name),
            format!("{} · {}", nic.ipv4, nic.link_speed_label),
            format!(
                "↓ {} / ↑ {}",
                format_bytes(nic.total_rx_bytes),
                format_bytes(nic.total_tx_bytes)
            ),
        )
    } else {
        (
            MonitorLabel::CardNetworkTitle.text(locale).to_owned(),
            m.net_adapter_summary.clone(),
            "—".to_owned(),
        )
    };

    let header = row()
        .w_full()
        .justify_between()
        .items_start()
        .gap(12.0)
        .child(title_with_dot(&title, &subtitle, pal.net_download, pal))
        .child(
            row()
                .gap(16.0)
                .center_y()
                .child(rate_kpi("↓", format_rate_bps(m.net_recv_bps), pal.net_download, pal))
                .child(rate_kpi("↑", format_rate_bps(m.net_sent_bps), pal.net_upload, pal)),
        );

    let spark = render_dual_sparkline(
        "monitor-ov-net-spark",
        &m.net_recv_history,
        &m.net_sent_history,
        52.0,
        DualSparklineSpec::new(pal.net_download, pal.net_upload)
            .grid(pal.chart_grid, 2)
            .reduce_motion(s.reduce_motion),
    );

    clickable_card("monitor-ov-card-network", MonitorTab::Network, pal, theme)
        .child(header)
        .child(spark)
        .child(card_footer(
            &format!("{} {}", MonitorLabel::TabPorts.text(locale), s.ports.len()),
            &totals_line,
            pal.text_tertiary,
            pal.text_tertiary,
        ))
}

fn clickable_card(key: &str, target: MonitorTab, pal: &MonitorPalette, theme: &MacTheme) -> El {
    col()
        .key(key)
        .role("button")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .padding(13.0)
        .gap(8.0)
        .radius(13.0)
        .continuous_corners()
        .fill(pal.card_fill)
        .border(theme.hairline_dip(), pal.card_border)
        .hover(pal.neutral_hover)
        .hit()
        .on_press(move |state: &mut NanoMonitorState| {
            state.select_tab(target);
        })
}

fn title_with_dot(title: &str, subtitle: &str, dot: Color, pal: &MonitorPalette) -> El {
    col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(2.0)
        .child(
            row()
                .gap(6.0)
                .center_y()
                .child(el().size(7.0, 7.0).radius(3.5).fill(dot).a11y_hidden())
                .child(
                    text(title.to_owned())
                        .font(MacTypography::single_line(MacTextRole::Subheadline, true))
                        .color(pal.text_primary)
                        .truncate(),
                ),
        )
        .child(
            text(subtitle.to_owned())
                .font(MacTypography::single_line(MacTextRole::Caption2, false))
                .color(pal.text_tertiary)
                .truncate(),
        )
}

fn card_header(
    title: &str,
    subtitle: &str,
    big_val: &str,
    right_sub: &str,
    accent: Color,
    pal: &MonitorPalette,
) -> El {
    row()
        .w_full()
        .justify_between()
        .items_start()
        .gap(8.0)
        .child(title_with_dot(title, subtitle, accent, pal))
        .child(
            col()
                .items_end()
                .gap(2.0)
                .child(
                    text(big_val.to_owned())
                        .font(MacTypography::single_line(MacTextRole::Title2, true).features("'tnum' 1"))
                        .color(accent),
                )
                .child(
                    text(right_sub.to_owned())
                        .font(MacTypography::single_line(MacTextRole::Caption2, false).features("'tnum' 1"))
                        .color(pal.text_secondary),
                ),
        )
}

fn card_footer(left: &str, right: &str, left_col: Color, right_col: Color) -> El {
    row()
        .w_full()
        .justify_between()
        .center_y()
        .gap(8.0)
        .child(
            text(left.to_owned())
                .font(MacTypography::single_line(MacTextRole::Caption2, false).features("'tnum' 1"))
                .color(left_col)
                .truncate(),
        )
        .child(
            text(right.to_owned())
                .font(MacTypography::single_line(MacTextRole::Caption2, true).features("'tnum' 1"))
                .color(right_col)
                .truncate(),
        )
}

fn banner_stat(label: &str, value: String, pal: &MonitorPalette) -> El {
    row()
        .gap(4.0)
        .center_y()
        .child(
            text(label.to_owned())
                .font(MacTypography::single_line(MacTextRole::Caption1, false))
                .color(pal.text_tertiary),
        )
        .child(
            text(value)
                .font(MacTypography::single_line(MacTextRole::Caption1, true).features("'tnum' 1"))
                .color(pal.text_primary),
        )
}

fn rate_kpi(arrow: &str, value: String, accent: Color, pal: &MonitorPalette) -> El {
    row()
        .gap(4.0)
        .center_y()
        .child(
            text(arrow.to_owned())
                .font(MacTypography::single_line(MacTextRole::Caption1, true))
                .color(pal.text_tertiary),
        )
        .child(
            text(value)
                .font(MacTypography::single_line(MacTextRole::Title3, true).features("'tnum' 1"))
                .color(accent),
        )
}
