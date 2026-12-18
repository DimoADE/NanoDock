//! Band 3 Tab 0 — Embedded CPU Load Summary strip and virtualized zebra-striped Process Table.

use macos_kit::MacTheme;
use macos_kit::containers::{
    MacScrollArea, MacTable, MacTableCell, MacTableColumn, MacTableRow, SortDirection,
    compute_virtual_window, mac_table_thumbnail_icon,
};
use macos_kit::icons::MacIcon;
use macos_kit::tokens::glass::ScrollEdgeStyle;
use macos_kit::tokens::typography::{MacTextRole, MacTypography};
use rune::{Align, Color, El, col, el, row, text};
use shell_ui::UiLocale;
use shell_ui::colors::MonitorPalette;
use shell_ui::monitor::{
    MonitorAccessLevel, MonitorLabel, MonitorMemoryPressure, MonitorProcessItem, NanoMonitorState,
    format_bytes, format_percent, format_uptime,
};

use crate::state::StudioState;

use super::build::ui_locale;

const PROCESS_ROW_HEIGHT: f32 = 28.0;
const PROCESS_VIEWPORT_HEIGHT: f32 = 264.0;

pub(super) fn build_cpu_processes_preview_tab(
    state: &StudioState,
    demo: &NanoMonitorState,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> El {
    let summary = build_cpu_summary_strip(state, demo, pal, theme);
    let table = build_virtual_process_table(state, demo, pal, theme);

    col()
        .key("nm-preview-cpu-pane")
        .w_full()
        .child(summary)
        .child(table)
}

fn build_cpu_summary_strip(
    state: &StudioState,
    demo: &NanoMonitorState,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> El {
    let locale = ui_locale(theme.language);
    let m = &demo.metrics;
    let pressure_color = match m.mem_pressure {
        MonitorMemoryPressure::Normal => pal.mem_pressure_green,
        MonitorMemoryPressure::Warning => pal.mem_pressure_amber,
        MonitorMemoryPressure::Critical => pal.mem_pressure_red,
    };

    let stats_row = row()
        .w_full()
        .gaps(16.0, 8.0)
        .flex_wrap()
        .items_center()
        .justify_between()
        .child(
            row()
                .gap(16.0)
                .flex_wrap()
                .items_center()
                .child(summary_stat_chip(
                    MonitorLabel::CardCpuHistory.text(locale),
                    format_percent(m.cpu_total_percent),
                    pal.cpu_total,
                    pal,
                ))
                .child(summary_stat_chip(
                    MonitorLabel::CardCpuKernel.text(locale),
                    format_percent(m.cpu_kernel_percent),
                    pal.cpu_kernel,
                    pal,
                ))
                .child(summary_stat_chip(
                    MonitorLabel::CardPeakCore.text(locale),
                    format!("#{} {}", m.peak_core_index, format_percent(m.peak_core_percent)),
                    pal.cpu_bottleneck_amber,
                    pal,
                ))
                .child(summary_stat_chip(
                    MonitorLabel::CardMemoryPressure.text(locale),
                    format!("{} / {}", format_bytes(m.mem_used_bytes), format_bytes(m.mem_total_bytes)),
                    pressure_color,
                    pal,
                ))
                .child(summary_stat_chip(
                    MonitorLabel::SummaryUptime.text(locale),
                    format_uptime(m.uptime_secs, locale),
                    pal.text_primary,
                    pal,
                )),
        )
        .child(
            text(format!(
                "{} {} · PID {}",
                demo.processes.len(),
                theme.tr("processes", "个进程"),
                state.monitor_specimen.selected_pid
            ))
            .font(MacTypography::single_line(MacTextRole::Caption2, true).features("'tnum' 1"))
            .color(pal.text_tertiary),
        );

    col()
        .key("nm-cpu-summary-strip")
        .w_full()
        .padding(12.0)
        .gap(8.0)
        .border_sides([0.0, 0.0, theme.hairline_dip(), 0.0], pal.card_border)
        .child(stats_row)
}

fn build_virtual_process_table(
    state: &StudioState,
    demo: &NanoMonitorState,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> El {
    let locale = ui_locale(theme.language);
    let mut rows: Vec<&MonitorProcessItem> = demo.processes.iter().collect();
    sort_demo_processes(
        &mut rows,
        state.monitor_specimen.sort_col.as_str(),
        state.monitor_specimen.sort_dir,
    );

    let scroll_y = state.monitor_specimen.table_scroll.current_offset_y();
    let slice =
        compute_virtual_window(rows.len(), PROCESS_ROW_HEIGHT, scroll_y, PROCESS_VIEWPORT_HEIGHT, 4);

    let columns = vec![
        MacTableColumn::new("name", MonitorLabel::ColProcessName.text(locale))
            .flex(1.8)
            .sortable(true),
        MacTableColumn::new("cpu", MonitorLabel::ColCpu.text(locale))
            .width(76.0)
            .align(Align::End)
            .sortable(true),
        MacTableColumn::new("memory", MonitorLabel::ColMemory.text(locale))
            .width(96.0)
            .align(Align::End)
            .sortable(true),
        MacTableColumn::new("gpu", MonitorLabel::ColGpu.text(locale))
            .width(74.0)
            .align(Align::End)
            .sortable(true),
        MacTableColumn::new("pid", MonitorLabel::ColPid.text(locale))
            .width(68.0)
            .align(Align::End)
            .sortable(true),
        MacTableColumn::new("status", MonitorLabel::ColStatus.text(locale)).width(102.0),
    ];

    let mut table = MacTable::new()
        .key("nm-specimen-proc-table")
        .columns(columns)
        .sort(state.monitor_specimen.sort_col.clone(), state.monitor_specimen.sort_dir)
        .row_height(PROCESS_ROW_HEIGHT)
        .first_column_inset(12.0)
        .window_active(state.window_active)
        .virtual_window_pre_sliced(slice)
        .on_sort(|s: &mut StudioState, col_id, dir, _tx| {
            s.monitor_specimen.sort_col = col_id.to_owned();
            s.monitor_specimen.sort_dir = dir;
        });

    for proc_item in &rows[slice.start..slice.end] {
        table = table.row(build_process_row(state, proc_item, locale, pal, theme));
    }

    el().w_full().h(PROCESS_VIEWPORT_HEIGHT).child(
        MacScrollArea::new("nm-specimen-proc-scroll", table.build(theme))
            .state(&state.monitor_specimen.table_scroll)
            .edge_style(ScrollEdgeStyle::Soft)
            .grow(1.0)
            .build(theme),
    )
}

fn build_process_row(
    state: &StudioState,
    p: &MonitorProcessItem,
    locale: UiLocale,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> MacTableRow {
    let selected = state.monitor_specimen.selected_pid == p.pid;
    let pid = p.pid;
    let glyph = if p.is_system {
        &MacIcon::CPU_CHIP
    } else if p.eco_qos {
        &MacIcon::BOLT_ECO
    } else {
        &MacIcon::GAUGE_SPEED
    };
    let tint = if p.eco_qos {
        pal.eco_qos_green
    } else if p.suspended {
        pal.suspended_amber
    } else if p.is_protected {
        pal.restricted_lock_fg
    } else {
        pal.cpu_total
    };

    MacTableRow::new(
        format!("nm-proc-row-{pid}"),
        vec![
            MacTableCell::text(p.name.clone()),
            MacTableCell::tabular(format_percent(p.cpu_percent)),
            MacTableCell::tabular(format_bytes(p.memory_working_set_bytes)),
            MacTableCell::tabular(format_percent(p.gpu_percent)),
            MacTableCell::tabular(pid.to_string()),
            MacTableCell::slot(process_status_pill(p, locale, pal, selected)),
        ],
    )
    .thumbnail(mac_table_thumbnail_icon(glyph, tint, theme))
    .selected(selected)
    .on_press(move |s: &mut StudioState| {
        s.monitor_specimen.selected_pid = pid;
    })
}

fn process_status_pill(
    p: &MonitorProcessItem,
    locale: UiLocale,
    pal: &MonitorPalette,
    selected: bool,
) -> El {
    let (label, fg, bg) = if p.suspended {
        (MonitorLabel::BadgeSuspended.text(locale), pal.suspended_amber, pal.suspended_bg)
    } else if p.eco_qos {
        (MonitorLabel::BadgeEcoQos.text(locale), pal.eco_qos_green, pal.eco_qos_bg)
    } else if p.is_protected {
        (MonitorLabel::BadgeProtected.text(locale), pal.restricted_lock_fg, pal.restricted_lock_bg)
    } else if p.access == MonitorAccessLevel::Restricted {
        (MonitorLabel::BadgeRestricted.text(locale), pal.restricted_lock_fg, pal.restricted_lock_bg)
    } else {
        (MonitorLabel::BadgeNormal.text(locale), pal.text_secondary, pal.card_elevated_fill)
    };
    let eff_fg = if selected { Color::WHITE } else { fg };
    let eff_bg = if selected { Color::WHITE.alpha(0.18) } else { bg };

    row()
        .h(18.0)
        .px(7.0)
        .radius(9.0)
        .center_y()
        .fill(eff_bg)
        .child(
            text(label)
                .font(MacTypography::single_line(MacTextRole::Caption2, true))
                .color(eff_fg),
        )
}

fn sort_demo_processes(rows: &mut [&MonitorProcessItem], col_id: &str, dir: SortDirection) {
    let asc = dir == SortDirection::Ascending;
    rows.sort_by(|a, b| {
        let ord = match col_id {
            "name" => a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()),
            "memory" => a.memory_working_set_bytes.cmp(&b.memory_working_set_bytes),
            "gpu" => a.gpu_percent.total_cmp(&b.gpu_percent),
            "pid" => a.pid.cmp(&b.pid),
            _ => a.cpu_percent.total_cmp(&b.cpu_percent),
        };
        if asc { ord } else { ord.reverse() }
    });
}

fn summary_stat_chip(label: &str, value: String, accent: Color, pal: &MonitorPalette) -> El {
    col()
        .gap(2.0)
        .child(
            text(label.to_owned())
                .font(MacTypography::single_line(MacTextRole::Caption2, false))
                .color(pal.text_tertiary),
        )
        .child(
            text(value)
                .font(MacTypography::single_line(MacTextRole::Subheadline, true).features("'tnum' 1"))
                .color(accent),
        )
}
