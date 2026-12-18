//! Band 2 — GPU Vector Telemetry Chart Primitives Gallery: dual-line CPU 60s sparkline,
//! per-core P/E load micro-bars, tri-color memory pressure segmented bar, and progress rings.

use macos_kit::controls::MacSwitch;
use macos_kit::icons::MacIcon;
use macos_kit::tokens::typography::{MacTextRole, MacTypography};
use macos_kit::{ControlSize, MacTheme};
use rune::{Color, El, col, el, row, text};
use shell_ui::charts::{
    CoreBarItem, DualSparklineSpec, ProgressRingParams, render_core_load_bars,
    render_dual_sparkline, render_linear_gauge, render_progress_ring,
    render_segmented_pressure_bar,
};
use shell_ui::colors::MonitorPalette;
use shell_ui::monitor::{NanoMonitorState, format_bytes, format_percent};

use crate::stage::{inner_bento_panel, inner_bento_panel_with_header, stage_card};
use crate::state::StudioState;

pub(super) fn build_charts_gallery_card(
    state: &StudioState,
    demo: &NanoMonitorState,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> El {
    let top_row = row()
        .w_full()
        .gaps(12.0, 12.0)
        .flex_wrap()
        .items_start()
        .child(
            el().grow(1.0)
                .shrink()
                .min_w(360.0)
                .child(build_cpu_sparkline_panel(demo, pal, theme).w_full()),
        )
        .child(
            el().grow(1.0)
                .shrink()
                .min_w(360.0)
                .child(build_core_bars_panel(state, demo, pal, theme).w_full()),
        );

    let bottom_row = row()
        .w_full()
        .gaps(12.0, 12.0)
        .flex_wrap()
        .items_start()
        .child(
            el().grow(1.0)
                .shrink()
                .min_w(360.0)
                .child(build_memory_pressure_panel(demo, pal, theme).w_full()),
        )
        .child(
            el().grow(1.0)
                .shrink()
                .min_w(360.0)
                .child(build_progress_rings_panel(demo, pal, theme).w_full()),
        );

    stage_card(
        theme.tr(
            "Band 2 — GPU Vector Telemetry Chart Primitives",
            "第二区 — GPU 矢量遥测图表原语画廊",
        ),
        Some(theme.tr(
            "Dual-line 60s history curves, P/E per-core load arrays with bottleneck highlight, tri-color memory pressure bars, and progress rings.",
            "双线 60 秒历史曲线、P/E 每核负荷微柱（含单核瓶颈高亮）、三色内存压力分段条与环形进度指示器。",
        )),
        theme,
        col().w_full().gap(12.0).child(top_row).child(bottom_row),
    )
}

fn build_cpu_sparkline_panel(
    demo: &NanoMonitorState,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> El {
    let m = &demo.metrics;
    let legend = row()
        .gap(10.0)
        .center_y()
        .child(metric_dot_label(
            &format!("{} {}", theme.tr("Total", "总计"), format_percent(m.cpu_total_percent)),
            pal.cpu_total,
            pal,
        ))
        .child(metric_dot_label(
            &format!("{} {}", theme.tr("Kernel", "内核态"), format_percent(m.cpu_kernel_percent)),
            pal.cpu_kernel,
            pal,
        ));

    let spark = render_dual_sparkline(
        "nm-gallery-cpu-spark",
        &m.cpu_history,
        &m.cpu_kernel_history,
        74.0,
        DualSparklineSpec::new(pal.cpu_total, pal.cpu_kernel)
            .grid(pal.chart_grid, 3)
            .fixed_range(Some((0.0, 100.0)))
            .reduce_motion(theme.reduce_motion),
    );

    let body = col()
        .w_full()
        .gap(8.0)
        .child(spark)
        .child(
            row()
                .w_full()
                .justify_between()
                .child(
                    text(theme.tr("60s window · 1s interval", "60 秒窗口 · 1 秒采样"))
                        .font(MacTypography::single_line(MacTextRole::Caption2, false))
                        .color(pal.text_tertiary),
                )
                .child(
                    text(format!("{}P + {}E", m.p_core_count, m.e_core_count))
                        .font(MacTypography::single_line(MacTextRole::Caption2, true).features("'tnum' 1"))
                        .color(pal.text_secondary),
                ),
        );

    inner_bento_panel_with_header(
        theme.tr("CPU 60s Dual-Line History", "CPU 60 秒双线曲线"),
        true,
        Some(legend),
        theme,
        body,
    )
}

fn build_core_bars_panel(
    state: &StudioState,
    demo: &NanoMonitorState,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> El {
    let m = &demo.metrics;
    let highlight = state.monitor_specimen.highlight_single_core_spike;
    let items: Vec<CoreBarItem> = m
        .cores
        .iter()
        .map(|c| CoreBarItem {
            load_01: (c.load_percent / 100.0).clamp(0.0, 1.0),
            is_efficiency: c.is_efficiency_core,
            is_bottleneck: highlight && c.index == m.peak_core_index,
            fill_color: if c.is_efficiency_core {
                pal.cpu_e_core
            } else {
                pal.cpu_p_core
            },
        })
        .collect();

    let spike_switch = MacSwitch::new(highlight)
        .key("nm-spike-highlight-switch")
        .size(ControlSize::Mini)
        .label(theme.tr("Peak Highlight", "峰值高亮"))
        .on_toggle(|s: &mut StudioState| {
            s.monitor_specimen.highlight_single_core_spike =
                !s.monitor_specimen.highlight_single_core_spike;
        })
        .build(theme);

    let bars = render_core_load_bars(
        "nm-gallery-core-bars",
        &items,
        62.0,
        pal.chart_track,
        pal.cpu_bottleneck_amber,
    );

    let legend = row()
        .w_full()
        .gap(12.0)
        .justify_between()
        .center_y()
        .child(
            row()
                .gap(10.0)
                .child(metric_dot_label("P-Cores (0..7)", pal.cpu_p_core, pal))
                .child(metric_dot_label("E-Cores (8..15)", pal.cpu_e_core, pal)),
        )
        .child(metric_dot_label(
            &format!("#{} {}", m.peak_core_index, format_percent(m.peak_core_percent)),
            pal.cpu_bottleneck_amber,
            pal,
        ));

    inner_bento_panel_with_header(
        theme.tr("Per-Core P / E Utilization (16 Threads)", "P / E 每核负荷分布（16 线程）"),
        true,
        Some(spike_switch),
        theme,
        col().w_full().gap(8.0).child(bars).child(legend),
    )
}

fn build_memory_pressure_panel(
    demo: &NanoMonitorState,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> El {
    let m = &demo.metrics;
    let total = m.mem_total_bytes.max(1) as f64;
    let used_f = (m.mem_used_bytes as f64 / total) as f32;
    let cached_f = (m.mem_cached_bytes as f64 / total) as f32;
    let commit_f = ((m.mem_committed_bytes.saturating_sub(m.mem_used_bytes)) as f64
        / m.mem_commit_limit_bytes.max(1) as f64) as f32;

    let normal_bar = render_segmented_pressure_bar(
        "nm-gallery-mem-normal",
        &[
            (used_f, pal.mem_pressure_green),
            (cached_f * 0.65, pal.mem_cached),
            (commit_f * 0.35, pal.mem_compressed),
        ],
        10.0,
        pal.chart_track,
    );
    let warn_bar = render_segmented_pressure_bar(
        "nm-gallery-mem-warn",
        &[(0.58, pal.mem_pressure_amber), (0.18, pal.mem_cached), (0.10, pal.mem_compressed)],
        8.0,
        pal.chart_track,
    );
    let crit_bar = render_segmented_pressure_bar(
        "nm-gallery-mem-crit",
        &[(0.74, pal.mem_pressure_red), (0.14, pal.mem_cached), (0.09, pal.mem_compressed)],
        8.0,
        pal.chart_track,
    );

    let vram_ratio = (m.gpu_vram_used_bytes as f64 / m.gpu_vram_budget_bytes.max(1) as f64) as f32;
    let vram_gauge =
        render_linear_gauge("nm-gallery-vram", vram_ratio, 6.0, pal.gpu_vram, pal.chart_track);

    let body = col()
        .w_full()
        .gap(8.0)
        .child(labeled_bar_row(
            theme.tr("Nominal (Active / Cached / Commit)", "平稳（已用 / 缓存 / 提交）"),
            format!("{} / {}", format_bytes(m.mem_used_bytes), format_bytes(m.mem_total_bytes)),
            pal.mem_pressure_green,
            normal_bar,
            pal,
        ))
        .child(labeled_bar_row(
            theme.tr("Warning Tier", "偏高压力档"),
            "78%".to_owned(),
            pal.mem_pressure_amber,
            warn_bar,
            pal,
        ))
        .child(labeled_bar_row(
            theme.tr("Critical Tier", "紧张压力档"),
            "94%".to_owned(),
            pal.mem_pressure_red,
            crit_bar,
            pal,
        ))
        .child(labeled_bar_row(
            theme.tr("GPU Dedicated VRAM", "GPU 独立显存"),
            format!(
                "{} / {}",
                format_bytes(m.gpu_vram_used_bytes),
                format_bytes(m.gpu_vram_budget_bytes)
            ),
            pal.gpu_vram,
            vram_gauge,
            pal,
        ));

    inner_bento_panel(
        theme.tr("Tri-Color Memory Pressure & Linear Gauge", "三色内存压力分段条与显存仪表"),
        true,
        theme,
        body,
    )
}

fn build_progress_rings_panel(
    demo: &NanoMonitorState,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> El {
    let m = &demo.metrics;
    let mem_pct = (m.mem_used_bytes as f64 / m.mem_total_bytes.max(1) as f64) as f32;
    let vram_pct = (m.gpu_vram_used_bytes as f64 / m.gpu_vram_budget_bytes.max(1) as f64) as f32;

    let specs = [
        ("cpu", "CPU", m.cpu_total_percent / 100.0, pal.cpu_total, &MacIcon::CPU_CHIP),
        ("mem", theme.tr("Memory", "内存"), mem_pct, pal.mem_pressure_green, &MacIcon::MEMORY_CHIP),
        ("gpu", "GPU", m.gpu_percent / 100.0, pal.gpu_primary, &MacIcon::GPU_CARD),
        ("vram", "VRAM", vram_pct, pal.gpu_vram, &MacIcon::INTERNAL_DRIVE),
    ];

    let mut rings = row().w_full().gaps(14.0, 12.0).flex_wrap().justify_between();
    for (id, lbl, val, fg, glyph) in specs {
        let pct_text = format!("{:.0}%", (val * 100.0).clamp(0.0, 100.0));
        let ring = render_progress_ring(
            &format!("nm-ring-{id}"),
            ProgressRingParams {
                value_01: val,
                diameter_dip: 72.0,
                stroke_dip: 6.5,
                fg_color: fg,
                track_color: pal.chart_track,
                center_color: pal.text_primary,
                center_label: Some(&pct_text),
                center_icon: Some(glyph),
            },
        );
        rings = rings.child(
            col()
                .gap(6.0)
                .items_center()
                .child(ring)
                .child(
                    text(lbl)
                        .font(MacTypography::single_line(MacTextRole::Caption1, true))
                        .color(pal.text_secondary),
                ),
        );
    }

    inner_bento_panel(
        theme.tr("GPU Vector Progress Rings", "GPU 矢量环形进度指示器"),
        true,
        theme,
        col()
            .w_full()
            .gap(10.0)
            .child(rings)
            .child(
                text(theme.tr(
                    "Tabular numerals keep live telemetry readouts rock-steady at 60Hz.",
                    "等宽数字排版确保实时监控读数跳动时不产生水平抖动。",
                ))
                .font(MacTypography::style(MacTextRole::Caption2, false))
                .color(pal.text_tertiary)
                .wrap(),
            ),
    )
}

fn metric_dot_label(label: &str, dot_color: Color, pal: &MonitorPalette) -> El {
    row()
        .gap(5.0)
        .center_y()
        .child(el().size(7.0, 7.0).radius(3.5).fill(dot_color))
        .child(
            text(label.to_owned())
                .font(MacTypography::single_line(MacTextRole::Caption2, false).features("'tnum' 1"))
                .color(pal.text_secondary),
        )
}

fn labeled_bar_row(
    label: &str,
    readout: String,
    accent: Color,
    bar: El,
    pal: &MonitorPalette,
) -> El {
    col()
        .w_full()
        .gap(4.0)
        .child(
            row()
                .w_full()
                .gap(10.0)
                .justify_between()
                .center_y()
                .child(
                    text(label.to_owned())
                        .font(MacTypography::single_line(MacTextRole::Caption2, false))
                        .color(pal.text_secondary),
                )
                .child(
                    text(readout)
                        .font(MacTypography::single_line(MacTextRole::Caption2, true).features("'tnum' 1"))
                        .color(accent),
                ),
        )
        .child(bar)
}
