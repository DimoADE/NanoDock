//! Collapsible right-hand device-specific Liquid Glass telemetry drawer (~310pt wide).
//!
//! Shown exclusively on the 5 hardware device tabs (`Cpu`, `Memory`, `Gpu`, `Disk`, `Network`),
//! completely replacing the old generic bottom dashboard drawer.

use macos_kit::MacTheme;
use macos_kit::containers::MacScrollArea;
use macos_kit::tokens::glass::ScrollEdgeStyle;
use macos_kit::tokens::typography::{MacTextRole, MacTypography};
use rune::{Color, El, col, row, text};

use shell_ui::charts::{
    DualSparklineSpec, SparklineStyle, render_dual_sparkline, render_linear_gauge,
    render_segmented_pressure_bar, render_sparkline,
};
use shell_ui::colors::{MonitorPalette, monitor_palette};

use super::format::{
    format_bytes, format_ghz_opt, format_grouped_u64, format_percent, format_rate_bps,
    format_temp_opt, format_watts_opt,
};
use super::model::{MonitorCoreLoad, MonitorMemoryPressure, MonitorTab};
use super::state::NanoMonitorState;
use super::strings::MonitorLabel;

pub(super) const DEVICE_DRAWER_WIDTH_DIP: f32 = 310.0;

pub(super) fn build_device_drawer(s: &NanoMonitorState, theme: &MacTheme) -> El {
    let pal = monitor_palette(s.dark, s.reduce_transparency);
    let inner = match s.active_tab {
        MonitorTab::Cpu => build_cpu_drawer(s, &pal, theme),
        MonitorTab::Memory => build_memory_drawer(s, &pal, theme),
        MonitorTab::Gpu => build_gpu_drawer(s, &pal, theme),
        MonitorTab::Disk => build_disk_drawer(s, &pal, theme),
        MonitorTab::Network => build_network_drawer(s, &pal, theme),
        _ => col(),
    };

    col()
        .key(format!("monitor-device-drawer-{}", s.active_tab.index()))
        .w(DEVICE_DRAWER_WIDTH_DIP)
        .h_full()
        .min_h(0.0)
        .fill(pal.drawer_fill)
        .border_sides([0.0, 0.0, 0.0, theme.hairline_dip()], pal.card_border)
        .child(
            MacScrollArea::new("monitor-device-drawer-scroll", inner.padding(12.0))
                .edge_style(ScrollEdgeStyle::Soft)
                .grow(1.0)
                .build(theme),
        )
}

fn build_cpu_drawer(s: &NanoMonitorState, pal: &MonitorPalette, theme: &MacTheme) -> El {
    let locale = s.locale;
    let m = &s.metrics;
    let peak_prefix = if m.peak_core_index < m.p_core_count { "P" } else { "E" };
    let spike_badge = pill_badge(
        &format!("{}{} {:.0}%", peak_prefix, m.peak_core_index, m.peak_core_percent.clamp(0.0, 100.0)),
        if m.peak_core_percent >= 75.0 { pal.cpu_bottleneck_amber } else { pal.text_secondary },
        if m.peak_core_percent >= 75.0 { pal.suspended_bg } else { pal.card_elevated_fill },
    );

    let freq_power = match (m.cpu_freq_ghz, m.cpu_power_w) {
        (Some(f), Some(w)) => format!("{f:.1}G · {w:.0}W"),
        (Some(f), None) => format!("{f:.2} GHz"),
        (None, Some(w)) => format!("{w:.0} W"),
        (None, None) => "—".to_owned(),
    };
    let kpis = row()
        .w_full()
        .gap(6.0)
        .child(kpi_box(MonitorLabel::DrawerCpuTotalLoad.text(locale), format_percent(m.cpu_total_percent), pal.cpu_total, pal, theme))
        .child(kpi_box(MonitorLabel::DrawerCpuTemp.text(locale), format_temp_opt(m.cpu_temp_c), pal.cpu_bottleneck_amber, pal, theme))
        .child(kpi_box(MonitorLabel::DrawerCpuFreqPower.text(locale), freq_power, pal.text_primary, pal, theme));

    let spark_card = drawer_card("drawer-cpu-spark-card", pal, theme)
        .child(card_top(
            MonitorLabel::DrawerCpuCurveTitle.text(locale),
            &format!("{} {}", MonitorLabel::CardCpuKernel.text(locale), format_percent(m.cpu_kernel_percent)),
            pal,
        ))
        .child(render_dual_sparkline(
            "drawer-cpu-spark",
            &m.cpu_history,
            &m.cpu_kernel_history,
            64.0,
            DualSparklineSpec::new(pal.cpu_total, pal.cpu_kernel)
                .grid(pal.chart_grid, 2)
                .fixed_range(Some((0.0, 100.0)))
                .reduce_motion(s.reduce_motion),
        ));

    let cores_card = build_per_core_grid_card(s, pal, theme);
    let details_card = build_cpu_details_card(s, pal, theme);

    col()
        .w_full()
        .gap(10.0)
        .child(drawer_header(MonitorLabel::DrawerCpuTitle.text(locale), spike_badge, pal))
        .child(kpis)
        .child(spark_card)
        .child(cores_card)
        .child(details_card)
}

fn build_per_core_grid_card(s: &NanoMonitorState, pal: &MonitorPalette, theme: &MacTheme) -> El {
    let locale = s.locale;
    let m = &s.metrics;
    let topo = if m.e_core_count > 0 {
        format!("{}P + {}E", m.p_core_count, m.e_core_count)
    } else {
        format!("{}", m.cores.len())
    };
    let mut grid = col().key("drawer-cpu-core-grid").w_full().gap(5.0);
    for chunk in m.cores.chunks(4) {
        let mut r = row().w_full().gap(5.0);
        for core in chunk {
            r = r.child(build_core_cell(core, s.highlight_single_core_spike, pal, theme));
        }
        grid = grid.child(r);
    }

    drawer_card("drawer-cpu-cores-card", pal, theme)
        .child(card_top(
            &format!("{} ({})", MonitorLabel::DrawerCpuPerCoreTitle.text(locale), m.cores.len()),
            &topo,
            pal,
        ))
        .child(grid)
}

fn build_core_cell(
    core: &MonitorCoreLoad,
    highlight_spike: bool,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> El {
    let pct = if core.load_percent.is_finite() {
        core.load_percent.clamp(0.0, 100.0)
    } else {
        0.0
    };
    let spike = highlight_spike && pct >= 80.0;
    let tag_txt = if core.is_efficiency_core {
        format!("E{}", core.index)
    } else {
        format!("P{}", core.index)
    };
    let (tag_fg, tag_bg) = if core.is_efficiency_core {
        (pal.cpu_e_core, pal.e_core_bg)
    } else {
        (pal.cpu_p_core, pal.p_core_bg)
    };
    let bar_col = if spike { pal.cpu_bottleneck_amber } else { tag_fg };
    let bar = render_linear_gauge(
        &format!("core-bar-{}", core.index),
        pct / 100.0,
        4.5,
        bar_col,
        pal.chart_track,
    );

    col()
        .key(format!("core-cell-{}", core.index))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .padding(5.0)
        .gap(4.0)
        .radius(7.0)
        .fill(if spike { pal.suspended_bg } else { pal.card_elevated_fill })
        .border(theme.hairline_dip(), if spike { pal.spike_border } else { pal.card_border })
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .child(
                    row()
                        .px(3.0)
                        .h(13.0)
                        .radius(3.0)
                        .center_y()
                        .fill(tag_bg)
                        .child(
                            text(tag_txt)
                                .font(MacTypography::single_line(MacTextRole::Caption2, true))
                                .color(tag_fg),
                        ),
                )
                .child(
                    text(format!("{pct:.0}%"))
                        .font(MacTypography::single_line(MacTextRole::Caption2, true).features("'tnum' 1"))
                        .color(if spike { pal.cpu_bottleneck_amber } else { pal.text_primary }),
                ),
        )
        .child(bar)
}

fn build_cpu_details_card(s: &NanoMonitorState, pal: &MonitorPalette, theme: &MacTheme) -> El {
    let locale = s.locale;
    let m = &s.metrics;
    let model = if m.cpu_model.is_empty() { "—".to_owned() } else { m.cpu_model.clone() };
    let clock = format!(
        "{} / {}",
        format_ghz_opt(m.cpu_base_freq_ghz),
        format_ghz_opt(m.cpu_freq_ghz)
    );
    let pth = format!(
        "{} / {} / {}",
        m.process_count,
        format_grouped_u64(u64::from(m.thread_count)),
        format_grouped_u64(u64::from(m.handle_count))
    );
    let ctx = m
        .context_switches_per_sec
        .map(|v| format!("{} /s", format_grouped_u64(v)))
        .unwrap_or_else(|| "—".to_owned());

    drawer_card("drawer-cpu-details-card", pal, theme)
        .child(
            text(MonitorLabel::DrawerCpuDetailsTitle.text(locale))
                .font(MacTypography::single_line(MacTextRole::Caption1, true))
                .color(pal.text_secondary),
        )
        .child(kv_row(MonitorLabel::DetailModel.text(locale), model, pal))
        .child(kv_row(MonitorLabel::DetailClock.text(locale), clock, pal))
        .child(kv_row(MonitorLabel::DetailProcThreadHandle.text(locale), pth, pal))
        .child(kv_row(MonitorLabel::DetailContextSwitches.text(locale), ctx, pal))
}

fn build_memory_drawer(s: &NanoMonitorState, pal: &MonitorPalette, theme: &MacTheme) -> El {
    let locale = s.locale;
    let m = &s.metrics;
    let total = m.mem_total_bytes.max(1) as f64;
    let used_pct = (m.mem_used_bytes as f64 / total * 100.0) as f32;
    let avail = m.mem_total_bytes.saturating_sub(m.mem_used_bytes);
    let (p_lbl, p_col, p_bg) = match m.mem_pressure {
        MonitorMemoryPressure::Normal => (MonitorLabel::PressureNormal.text(locale), pal.mem_pressure_green, pal.eco_qos_bg),
        MonitorMemoryPressure::Warning => (MonitorLabel::PressureWarning.text(locale), pal.mem_pressure_amber, pal.suspended_bg),
        MonitorMemoryPressure::Critical => (MonitorLabel::PressureCritical.text(locale), pal.mem_pressure_red, pal.high_load_bg),
    };
    let kpis = row()
        .w_full()
        .gap(6.0)
        .child(kpi_box(MonitorLabel::CardMemUsed.text(locale), format_bytes(m.mem_used_bytes), p_col, pal, theme))
        .child(kpi_box(MonitorLabel::DrawerMemAvailable.text(locale), format_bytes(avail), pal.text_primary, pal, theme));

    let spark_card = drawer_card("drawer-mem-spark-card", pal, theme)
        .child(card_top(MonitorLabel::DrawerMemCurveTitle.text(locale), &format_percent(used_pct), pal))
        .child(render_sparkline(
            "drawer-mem-spark",
            &m.mem_history,
            62.0,
            SparklineStyle::new(p_col)
                .grid(pal.chart_grid, 2)
                .fixed_range(Some((0.0, 100.0)))
                .reduce_motion(s.reduce_motion),
        ));

    let comp_bar = render_segmented_pressure_bar(
        "drawer-mem-seg-bar",
        &[
            ((m.mem_used_bytes as f64 / total) as f32, p_col),
            ((m.mem_cached_bytes as f64 / total) as f32 * 0.65, pal.mem_cached),
            (((m.mem_compressed_bytes as f64 / total) as f32).max(0.03), pal.mem_compressed),
        ],
        8.0,
        pal.chart_track,
    );
    let speed_txt = m
        .mem_speed_mhz
        .map(|mhz| format!("{mhz} MT/s"))
        .unwrap_or_else(|| "—".to_owned());

    let comp_card = drawer_card("drawer-mem-comp-card", pal, theme)
        .child(card_top(
            &format!("{} ({})", MonitorLabel::DrawerMemComposition.text(locale), format_bytes(m.mem_total_bytes)),
            &format!("{} {}", MonitorLabel::DetailCompressedMemory.text(locale), format_bytes(m.mem_compressed_bytes)),
            pal,
        ))
        .child(comp_bar)
        .child(kv_row(MonitorLabel::DetailActiveMemory.text(locale), format_bytes(m.mem_used_bytes), pal))
        .child(kv_row(MonitorLabel::CardMemCached.text(locale), format_bytes(m.mem_cached_bytes), pal))
        .child(kv_row(
            MonitorLabel::CardMemCommitted.text(locale),
            format!("{} / {}", format_bytes(m.mem_committed_bytes), format_bytes(m.mem_commit_limit_bytes)),
            pal,
        ))
        .child(kv_row(
            MonitorLabel::DetailMemoryPools.text(locale),
            format!("{} / {}", format_bytes(m.mem_paged_pool_bytes), format_bytes(m.mem_non_paged_pool_bytes)),
            pal,
        ))
        .child(kv_row(MonitorLabel::DetailMemorySpeed.text(locale), speed_txt, pal));

    col()
        .w_full()
        .gap(10.0)
        .child(drawer_header(MonitorLabel::DrawerMemTitle.text(locale), pill_badge(p_lbl, p_col, p_bg), pal))
        .child(kpis)
        .child(spark_card)
        .child(comp_card)
}

fn build_gpu_drawer(s: &NanoMonitorState, pal: &MonitorPalette, theme: &MacTheme) -> El {
    let locale = s.locale;
    let m = &s.metrics;
    let badge_txt = format!("{} · {}", format_temp_opt(m.gpu_temp_c), format_watts_opt(m.gpu_power_w));
    let kpis = row()
        .w_full()
        .gap(6.0)
        .child(kpi_box(MonitorLabel::DrawerGpu3d.text(locale), format_percent(m.gpu_engine_3d_percent), pal.gpu_primary, pal, theme))
        .child(kpi_box(MonitorLabel::DrawerGpuVideo.text(locale), format_percent(m.gpu_engine_video_percent), pal.gpu_secondary, pal, theme))
        .child(kpi_box(MonitorLabel::DrawerGpuCopy.text(locale), format_percent(m.gpu_engine_copy_percent), pal.cpu_e_core, pal, theme));

    let spark_card = drawer_card("drawer-gpu-spark-card", pal, theme)
        .child(card_top(MonitorLabel::DrawerGpuCurveTitle.text(locale), &format_percent(m.gpu_percent), pal))
        .child(render_sparkline(
            "drawer-gpu-spark",
            &m.gpu_history,
            64.0,
            SparklineStyle::new(pal.gpu_primary)
                .grid(pal.chart_grid, 2)
                .fixed_range(Some((0.0, 100.0)))
                .reduce_motion(s.reduce_motion),
        ));

    let vram_ratio = if m.gpu_vram_budget_bytes > 0 {
        (m.gpu_vram_used_bytes as f64 / m.gpu_vram_budget_bytes as f64) as f32
    } else {
        0.0
    };
    let vram_bar = render_linear_gauge("drawer-gpu-vram-bar", vram_ratio, 7.0, pal.gpu_vram, pal.chart_track);
    let model = if m.gpu_name.is_empty() { "—".to_owned() } else { m.gpu_name.clone() };
    let driver = if m.gpu_driver_version.is_empty() { "—".to_owned() } else { m.gpu_driver_version.clone() };

    let vram_card = drawer_card("drawer-gpu-vram-card", pal, theme)
        .child(card_top(
            MonitorLabel::CardGpuVram.text(locale),
            &format!("{} / {}", format_bytes(m.gpu_vram_used_bytes), format_bytes(m.gpu_vram_budget_bytes)),
            pal,
        ))
        .child(vram_bar)
        .child(kv_row(
            MonitorLabel::DrawerGpuSharedVram.text(locale),
            format!("{} / {}", format_bytes(m.gpu_shared_vram_used_bytes), format_bytes(m.gpu_shared_vram_budget_bytes)),
            pal,
        ))
        .child(kv_row(MonitorLabel::DetailModel.text(locale), model, pal))
        .child(kv_row(MonitorLabel::DrawerGpuDriver.text(locale), driver, pal));

    col()
        .w_full()
        .gap(10.0)
        .child(drawer_header(
            MonitorLabel::DrawerGpuTitle.text(locale),
            pill_badge(&badge_txt, pal.text_secondary, pal.card_elevated_fill),
            pal,
        ))
        .child(kpis)
        .child(spark_card)
        .child(vram_card)
}

fn build_disk_drawer(s: &NanoMonitorState, pal: &MonitorPalette, theme: &MacTheme) -> El {
    let locale = s.locale;
    let m = &s.metrics;
    let active_idx = if m.disk_health.is_empty() {
        0
    } else {
        s.selected_disk_index.min(m.disk_health.len() - 1)
    };
    let selected = m.disk_health.get(active_idx);
    let (badge_txt, badge_fg, badge_bg) = match selected {
        Some(d) => {
            let st = if d.healthy {
                MonitorLabel::CardDiskHealthOk.text(locale)
            } else {
                MonitorLabel::CardDiskHealthWarn.text(locale)
            };
            (
                format!("{st} · {}", format_temp_opt(d.temperature_c)),
                if d.healthy { pal.eco_qos_green } else { pal.suspended_amber },
                if d.healthy { pal.eco_qos_bg } else { pal.suspended_bg },
            )
        }
        None => ("—".to_owned(), pal.text_secondary, pal.card_elevated_fill),
    };

    let mut chips = row().w_full().gap(5.0).flex_wrap();
    for (idx, _) in m.disk_health.iter().enumerate() {
        let active = idx == active_idx;
        chips = chips.child(switcher_chip(
            &format!("drawer-disk-chip-{idx}"),
            &format!("Disk {idx}"),
            active,
            move |state: &mut NanoMonitorState| state.selected_disk_index = idx,
            pal,
            theme,
        ));
    }

    let read_bps = selected.map_or(m.disk_read_bps, |d| if d.read_bps > 0 { d.read_bps } else { m.disk_read_bps });
    let write_bps = selected.map_or(m.disk_write_bps, |d| if d.write_bps > 0 { d.write_bps } else { m.disk_write_bps });
    let active_pct = selected.map_or(0.0, |d| d.active_percent.clamp(0.0, 100.0));
    let kpis = row()
        .w_full()
        .gap(6.0)
        .child(kpi_box(MonitorLabel::ColDiskRead.text(locale), format_rate_bps(read_bps), pal.disk_read, pal, theme))
        .child(kpi_box(MonitorLabel::ColDiskWrite.text(locale), format_rate_bps(write_bps), pal.disk_write, pal, theme));

    let spark_card = drawer_card("drawer-disk-spark-card", pal, theme)
        .child(card_top(
            MonitorLabel::DrawerDiskCurveTitle.text(locale),
            &format!("{} {:.0}%", MonitorLabel::DrawerDiskActive.text(locale), active_pct),
            pal,
        ))
        .child(render_dual_sparkline(
            "drawer-disk-spark",
            &m.disk_read_history,
            &m.disk_write_history,
            64.0,
            DualSparklineSpec::new(pal.disk_read, pal.disk_write)
                .grid(pal.chart_grid, 2)
                .reduce_motion(s.reduce_motion),
        ));

    let health_card = build_disk_health_card(selected, locale, pal, theme);

    let mut out = col()
        .w_full()
        .gap(10.0)
        .child(drawer_header(
            MonitorLabel::DrawerDiskTitle.text(locale),
            pill_badge(&badge_txt, badge_fg, badge_bg),
            pal,
        ));
    if m.disk_health.len() > 1 {
        out = out.child(chips);
    }
    out.child(kpis).child(spark_card).child(health_card)
}

fn build_disk_health_card(
    selected: Option<&super::model::MonitorDiskHealth>,
    locale: nano_i18n::UiLocale,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> El {
    let Some(d) = selected else {
        return drawer_card("drawer-disk-health-empty", pal, theme).child(
            text(MonitorLabel::CardDiskSmartAdminHint.text(locale))
                .font(MacTypography::style(MacTextRole::Caption2, false))
                .color(pal.text_tertiary)
                .wrap(),
        );
    };
    let life_pct = d.wear_percent.map_or(100, |w| 100u8.saturating_sub(w));
    let life_bar = render_linear_gauge(
        "drawer-disk-life-bar",
        f32::from(life_pct) / 100.0,
        7.0,
        if d.healthy { pal.eco_qos_green } else { pal.suspended_amber },
        pal.chart_track,
    );
    let iface = if d.interface_name.is_empty() { "NVMe".to_owned() } else { d.interface_name.clone() };
    let latency = format!("{:.1} ms", d.avg_latency_ms.max(0.0));

    drawer_card("drawer-disk-health-card", pal, theme)
        .child(card_top(
            MonitorLabel::DrawerDiskSmartTitle.text(locale),
            &format!("{} {}%", MonitorLabel::DrawerDiskLifeLeft.text(locale), life_pct),
            pal,
        ))
        .child(life_bar)
        .child(kv_row(MonitorLabel::DetailModel.text(locale), d.device_name.clone(), pal))
        .child(kv_row(MonitorLabel::DetailBusInterface.text(locale), iface, pal))
        .child(kv_row(MonitorLabel::DetailAvgLatency.text(locale), latency, pal))
}

fn build_network_drawer(s: &NanoMonitorState, pal: &MonitorPalette, theme: &MacTheme) -> El {
    let locale = s.locale;
    let m = &s.metrics;
    let active_idx = if m.nics.is_empty() {
        0
    } else {
        s.selected_nic_index.min(m.nics.len() - 1)
    };
    let selected = m.nics.get(active_idx);
    let link_badge = match selected {
        Some(n) if n.connected => pill_badge(&n.link_speed_label, pal.eco_qos_green, pal.eco_qos_bg),
        Some(_) => pill_badge(MonitorLabel::DetailDisconnected.text(locale), pal.text_tertiary, pal.card_elevated_fill),
        None => pill_badge("—", pal.text_tertiary, pal.card_elevated_fill),
    };

    let mut chips = row().w_full().gap(5.0).flex_wrap();
    for (idx, nic) in m.nics.iter().enumerate() {
        let short = nic.name.split('·').next().unwrap_or(&nic.name).trim();
        chips = chips.child(switcher_chip(
            &format!("drawer-nic-chip-{idx}"),
            short,
            idx == active_idx,
            move |state: &mut NanoMonitorState| state.selected_nic_index = idx,
            pal,
            theme,
        ));
    }

    let rx_bps = selected.map_or(m.net_recv_bps, |n| n.rx_bps);
    let tx_bps = selected.map_or(m.net_sent_bps, |n| n.tx_bps);
    let kpis = row()
        .w_full()
        .gap(6.0)
        .child(kpi_box(MonitorLabel::ColNetRecv.text(locale), format_rate_bps(rx_bps), pal.net_download, pal, theme))
        .child(kpi_box(MonitorLabel::ColNetSent.text(locale), format_rate_bps(tx_bps), pal.net_upload, pal, theme));

    let spark_card = drawer_card("drawer-net-spark-card", pal, theme)
        .child(card_top(
            MonitorLabel::DrawerNetCurveTitle.text(locale),
            &format!("{} {}", MonitorLabel::TabPorts.text(locale), s.ports.len()),
            pal,
        ))
        .child(render_dual_sparkline(
            "drawer-net-spark",
            &m.net_recv_history,
            &m.net_sent_history,
            64.0,
            DualSparklineSpec::new(pal.net_download, pal.net_upload)
                .grid(pal.chart_grid, 2)
                .reduce_motion(s.reduce_motion),
        ));

    let (nic_name, ipv4, link, total_rx, total_tx) = match selected {
        Some(n) => (
            n.name.clone(),
            if n.ipv4.is_empty() { MonitorLabel::DetailDisconnected.text(locale).to_owned() } else { n.ipv4.clone() },
            if n.link_speed_label.is_empty() { "—".to_owned() } else { n.link_speed_label.clone() },
            format_bytes(n.total_rx_bytes),
            format_bytes(n.total_tx_bytes),
        ),
        None => (m.net_adapter_summary.clone(), "—".to_owned(), "—".to_owned(), "—".to_owned(), "—".to_owned()),
    };

    let info_card = drawer_card("drawer-net-info-card", pal, theme)
        .child(
            text(MonitorLabel::DrawerNetAdapterInfo.text(locale))
                .font(MacTypography::single_line(MacTextRole::Caption1, true))
                .color(pal.text_secondary),
        )
        .child(kv_row(MonitorLabel::DetailModel.text(locale), nic_name, pal))
        .child(kv_row(MonitorLabel::DetailIpv4.text(locale), ipv4, pal))
        .child(kv_row(MonitorLabel::DetailLinkSpeed.text(locale), link, pal))
        .child(kv_row(MonitorLabel::DetailSessionRx.text(locale), total_rx, pal))
        .child(kv_row(MonitorLabel::DetailSessionTx.text(locale), total_tx, pal));

    let mut out = col()
        .w_full()
        .gap(10.0)
        .child(drawer_header(MonitorLabel::DrawerNetTitle.text(locale), link_badge, pal));
    if m.nics.len() > 1 {
        out = out.child(chips);
    }
    out.child(kpis).child(spark_card).child(info_card)
}

fn drawer_header(title: &str, badge: El, pal: &MonitorPalette) -> El {
    row()
        .w_full()
        .justify_between()
        .center_y()
        .gap(6.0)
        .child(
            text(title.to_owned())
                .font(MacTypography::single_line(MacTextRole::Subheadline, true))
                .color(pal.text_primary)
                .truncate(),
        )
        .child(badge)
}

fn drawer_card(key: &str, pal: &MonitorPalette, theme: &MacTheme) -> El {
    col()
        .key(key)
        .w_full()
        .padding(10.0)
        .gap(7.0)
        .radius(11.0)
        .continuous_corners()
        .fill(pal.card_fill)
        .border(theme.hairline_dip(), pal.card_border)
}

fn card_top(left: &str, right: &str, pal: &MonitorPalette) -> El {
    row()
        .w_full()
        .justify_between()
        .center_y()
        .gap(6.0)
        .child(
            text(left.to_owned())
                .font(MacTypography::single_line(MacTextRole::Caption1, true))
                .color(pal.text_secondary)
                .truncate(),
        )
        .child(
            text(right.to_owned())
                .font(MacTypography::single_line(MacTextRole::Caption2, false).features("'tnum' 1"))
                .color(pal.text_tertiary),
        )
}

fn kpi_box(label: &str, value: String, accent: Color, pal: &MonitorPalette, theme: &MacTheme) -> El {
    col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .px(8.0)
        .py(7.0)
        .gap(2.0)
        .radius(8.0)
        .fill(pal.card_fill)
        .border(theme.hairline_dip(), pal.card_border)
        .child(
            text(label.to_owned())
                .font(MacTypography::single_line(MacTextRole::Caption2, false))
                .color(pal.text_tertiary)
                .truncate(),
        )
        .child(
            text(value)
                .font(MacTypography::single_line(MacTextRole::Subheadline, true).features("'tnum' 1"))
                .color(accent)
                .truncate(),
        )
}

fn kv_row(label: &str, value: String, pal: &MonitorPalette) -> El {
    row()
        .w_full()
        .justify_between()
        .center_y()
        .gap(8.0)
        .child(
            text(label.to_owned())
                .font(MacTypography::single_line(MacTextRole::Caption2, false))
                .color(pal.text_tertiary),
        )
        .child(
            text(value)
                .font(MacTypography::single_line(MacTextRole::Caption2, true).features("'tnum' 1"))
                .color(pal.text_primary)
                .truncate(),
        )
}

fn pill_badge(label: &str, fg: Color, bg: Color) -> El {
    row()
        .h(18.0)
        .px(7.0)
        .radius(9.0)
        .center_y()
        .fill(bg)
        .child(
            text(label.to_owned())
                .font(MacTypography::single_line(MacTextRole::Caption2, true).features("'tnum' 1"))
                .color(fg),
        )
}

fn switcher_chip(
    key: &str,
    label: &str,
    active: bool,
    on_press: impl Fn(&mut NanoMonitorState) + 'static,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .h(22.0)
        .px(8.0)
        .radius(11.0)
        .center_y()
        .fill(if active { pal.chip_active_bg } else { pal.card_fill })
        .border(theme.hairline_dip(), if active { pal.chip_active_border } else { pal.card_border })
        .hover(pal.neutral_hover)
        .hit()
        .on_press(on_press)
        .child(
            text(label.to_owned())
                .font(MacTypography::single_line(MacTextRole::Caption2, active))
                .color(if active { pal.chip_active_fg } else { pal.text_secondary }),
        )
}
