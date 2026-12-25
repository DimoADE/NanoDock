//! Virtualized process table (`MacTable`) and process grouping / hierarchy outline
//! (`MacOutlineView`) for NanoMonitor v2:
//! - `Processes` tab: sub-toolbar with filter chips + Heat Shading switch, 7-column all-metrics
//!   table supporting Grouped (by app), Flat, and Tree modes.
//! - 5 Hardware Device tabs: focused compact tables sized for the right-hand telemetry drawer.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use macos_kit::containers::{
    MacOutlineNode, MacOutlineView, MacScrollArea, MacScrollState, MacTable, MacTableCell,
    MacTableColumn, MacTableRow, SortDirection,
};
use macos_kit::controls::MacSwitch;
use macos_kit::icons::MacIcon;
use macos_kit::tokens::glass::ScrollEdgeStyle;
use macos_kit::tokens::typography::{MacTextRole, MacTypography};
use macos_kit::{ControlSize, MacTheme};
use rune::{Align, Color, El, PointerPress, SurfaceFit, Tx, col, el, icon, row, text};

use shell_ui::colors::{MonitorPalette, monitor_palette};

use super::format::{format_bytes, format_percent, format_rate_bps};
use super::model::{
    MonitorAccessLevel, MonitorAction, MonitorProcessItem, MonitorSortColumn, MonitorTab,
    ProcessFilterChip, ProcessViewMode, SortDir,
};
use super::state::NanoMonitorState;
use super::strings::MonitorLabel;

const ROW_HEIGHT_DIP: f32 = 28.0;
const SUBBAR_HEIGHT_DIP: f32 = 38.0;
const MIB: u64 = 1024 * 1024;
const KIB: u64 = 1024;

pub(super) fn build_process_table_area(
    s: &NanoMonitorState,
    theme: &MacTheme,
    viewport_height_dip: f32,
) -> El {
    let _ = viewport_height_dip;
    let pal = monitor_palette(s.dark, s.reduce_transparency);
    let show_subbar = s.active_tab == MonitorTab::Processes;

    let row_indices = s.filtered_sorted_process_indices();
    let body = if row_indices.is_empty() {
        build_empty_state(MonitorLabel::ProcessEmpty.text(s.locale), theme)
    } else {
        let columns = columns_for_tab(s.active_tab, s.locale);
        let table_el = if s.active_tab == MonitorTab::Processes {
            match s.effective_proc_view_mode() {
                ProcessViewMode::Grouped => {
                    build_grouped_outline(s, &row_indices, columns, &pal, theme)
                }
                ProcessViewMode::Tree => build_tree_outline(s, &row_indices, columns, &pal, theme),
                ProcessViewMode::Flat => build_flat_table(s, row_indices, columns, &pal, theme),
            }
        } else {
            // Hardware tabs (CPU / Memory / GPU / Disk / Network) do not expose the Grouped/Flat/Tree
            // toolbar switcher, so always present a flat metric-sorted list instead of locking them
            // into a collapsed tree.
            build_flat_table(s, row_indices, columns, &pal, theme)
        };

        wrap_virtual_scroll_area("monitor-proc-scroll", table_el, &s.scroll_state, theme)
    };

    let mut pane = col()
        .key(format!("monitor-proc-pane-{}", s.active_tab.index()))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .min_h(0.0);
    if show_subbar {
        pane = pane.child(build_processes_subbar(s, &pal, theme));
    }
    pane.child(body)
}

fn build_processes_subbar(s: &NanoMonitorState, pal: &MonitorPalette, theme: &MacTheme) -> El {
    let locale = s.locale;
    let total_count = s.processes.len();
    let chips = row()
        .gap(5.0)
        .center_y()
        .child(filter_chip(
            "monitor-chip-all",
            &format!("{} ({total_count})", MonitorLabel::FilterAll.text(locale)),
            s.proc_filter == ProcessFilterChip::All,
            ProcessFilterChip::All,
            pal,
            theme,
        ))
        .child(filter_chip(
            "monitor-chip-apps",
            MonitorLabel::FilterAppsOnly.text(locale),
            s.proc_filter == ProcessFilterChip::AppsOnly,
            ProcessFilterChip::AppsOnly,
            pal,
            theme,
        ))
        .child(filter_chip(
            "monitor-chip-heavy",
            MonitorLabel::FilterHeavy.text(locale),
            s.proc_filter == ProcessFilterChip::Heavy,
            ProcessFilterChip::Heavy,
            pal,
            theme,
        ))
        .child(filter_chip(
            "monitor-chip-eco",
            MonitorLabel::FilterEcoMode.text(locale),
            s.proc_filter == ProcessFilterChip::EcoMode,
            ProcessFilterChip::EcoMode,
            pal,
            theme,
        ));

    let next_heat = !s.heat_shading;
    let heat_toggle = row()
        .gap(6.0)
        .center_y()
        .child(
            text(MonitorLabel::ToggleHeatShading.text(locale))
                .font(MacTypography::single_line(MacTextRole::Caption2, false))
                .color(pal.text_secondary),
        )
        .child(
            MacSwitch::new(s.heat_shading)
                .key("monitor-heat-shading-sw")
                .size(ControlSize::Mini)
                .label(MonitorLabel::ToggleHeatShading.text(locale))
                .hide_label()
                .on_toggle(move |state: &mut NanoMonitorState| {
                    state.heat_shading = next_heat;
                    state.emit(MonitorAction::SetHeatShading(next_heat));
                })
                .build(theme),
        );

    row()
        .key("monitor-proc-subbar")
        .w_full()
        .h(SUBBAR_HEIGHT_DIP)
        .px(14.0)
        .justify_between()
        .center_y()
        .gap(8.0)
        .border_sides([0.0, 0.0, theme.hairline_dip(), 0.0], pal.card_border)
        .child(chips)
        .child(heat_toggle)
}

fn filter_chip(
    key: &str,
    label: &str,
    active: bool,
    chip: ProcessFilterChip,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .h(22.0)
        .px(9.0)
        .radius(11.0)
        .center_y()
        .fill(if active { pal.chip_active_bg } else { pal.card_fill })
        .border(
            theme.hairline_dip(),
            if active { pal.chip_active_border } else { pal.card_border },
        )
        .hover(pal.neutral_hover)
        .hit()
        .on_press(move |state: &mut NanoMonitorState| {
            state.proc_filter = chip;
            state.frozen_order = None;
        })
        .child(
            text(label.to_owned())
                .font(MacTypography::single_line(MacTextRole::Caption2, active))
                .color(if active { pal.chip_active_fg } else { pal.text_secondary }),
        )
}

pub(super) fn wrap_virtual_scroll_area(
    scroll_key: &'static str,
    table_el: El,
    scroll_state: &MacScrollState,
    theme: &MacTheme,
) -> El {
    MacScrollArea::new(scroll_key, table_el)
        .state(scroll_state)
        .edge_style(ScrollEdgeStyle::Soft)
        .grow(1.0)
        .build(theme)
}

fn build_flat_table(
    s: &NanoMonitorState,
    row_indices: Vec<usize>,
    columns: Vec<MacTableColumn>,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> El {
    let count = row_indices.len();
    let indices = Arc::new(row_indices);
    let keys_idx = Arc::clone(&indices);
    let build_idx = Arc::clone(&indices);
    let pal_owned = *pal;
    let theme_owned = *theme;

    MacTable::new()
        .key("monitor-proc-table")
        .columns(columns)
        .sort(s.sort_col.id(), to_kit_dir(s.sort_dir))
        .row_height(ROW_HEIGHT_DIP)
        .first_column_inset(14.0)
        .window_active(s.window_active)
        .on_sort(|state: &mut NanoMonitorState, col_id: &str, _dir, _tx| {
            if let Some(col) = MonitorSortColumn::from_id(col_id) {
                state.toggle_sort(col);
            }
        })
        .build_native_virtual_rows(
            count,
            move |st: &NanoMonitorState, i| {
                let pid = st
                    .processes
                    .get(keys_idx[i])
                    .map_or(i as u32, |p| p.pid);
                Cow::Owned(format!("proc-row-{pid}"))
            },
            move |st: &NanoMonitorState, i| {
                let p = &st.processes[build_idx[i]];
                build_flat_row(st, p, &pal_owned, &theme_owned)
            },
            theme,
        )
}

fn build_flat_row(
    s: &NanoMonitorState,
    p: &MonitorProcessItem,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> MacTableRow {
    let selected = s.selected_pid.is_some_and(|(pid, _)| pid == p.pid);
    let pid = p.pid;
    let creation = p.creation_time_100ns;
    let mut cells = Vec::with_capacity(7);
    cells.push(MacTableCell::text(p.name.clone()));
    cells.extend(metric_cells_for_tab(s, p, pal, selected, theme));

    MacTableRow::new(format!("proc-row-{pid}"), cells)
        .thumbnail(process_icon_slot(s, p, theme))
        .selected(selected)
        .on_press(move |state: &mut NanoMonitorState| {
            state.selected_pid = Some((pid, creation));
            state.context_menu = None;
            state.sync_frozen_order();
        })
        .on_double_press(move |state: &mut NanoMonitorState| {
            state.selected_pid = Some((pid, creation));
            state.open_inspector(pid, creation);
        })
        .on_secondary_press(move |state: &mut NanoMonitorState, pt: PointerPress, _tx: &mut Tx| {
            state.open_context_menu(pid, pt.x, pt.y);
        })
}

enum FlatGroupedRow {
    Leaf {
        proc_idx: usize,
        depth: usize,
        key: String,
    },
    Group {
        name: String,
        key: String,
        proc_indices: Vec<usize>,
        expanded: bool,
    },
}

fn build_grouped_outline(
    s: &NanoMonitorState,
    row_indices: &[usize],
    columns: Vec<MacTableColumn>,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> El {
    let mut group_order: Vec<String> = Vec::new();
    let mut grouped: HashMap<String, Vec<usize>> = HashMap::new();
    for &idx in row_indices {
        let p = &s.processes[idx];
        let key = if p.app_group.trim().is_empty() {
            p.name.clone()
        } else {
            p.app_group.clone()
        };
        if !grouped.contains_key(&key) {
            group_order.push(key.clone());
        }
        grouped.entry(key).or_default().push(idx);
    }

    let mut flat: Vec<FlatGroupedRow> = Vec::with_capacity(row_indices.len());
    for group_name in group_order {
        let Some(items) = grouped.remove(&group_name) else {
            continue;
        };
        if items.len() == 1 {
            let proc_idx = items[0];
            let pid = s.processes[proc_idx].pid;
            flat.push(FlatGroupedRow::Leaf {
                proc_idx,
                depth: 0,
                key: format!("proc-node-{pid}"),
            });
        } else {
            let expanded = s.expanded_groups.contains(&group_name);
            let node_id = format!("proc-group-{group_name}");
            let child_indices = if expanded { items.clone() } else { Vec::new() };
            flat.push(FlatGroupedRow::Group {
                name: group_name,
                key: node_id,
                proc_indices: items,
                expanded,
            });
            for child_idx in child_indices {
                let pid = s.processes[child_idx].pid;
                flat.push(FlatGroupedRow::Leaf {
                    proc_idx: child_idx,
                    depth: 1,
                    key: format!("proc-node-{pid}"),
                });
            }
        }
    }

    let count = flat.len();
    let flat_arc = Arc::new(flat);
    let keys_arc = Arc::clone(&flat_arc);
    let build_arc = Arc::clone(&flat_arc);
    let pal_owned = *pal;
    let theme_owned = *theme;

    MacOutlineView::new()
        .key("monitor-proc-grouped")
        .columns(columns)
        .sort(s.sort_col.id(), to_kit_dir(s.sort_dir))
        .row_height(ROW_HEIGHT_DIP)
        .first_column_inset(14.0)
        .window_active(s.window_active)
        .on_sort(|state: &mut NanoMonitorState, col_id: &str, _dir, _tx| {
            if let Some(col) = MonitorSortColumn::from_id(col_id) {
                state.toggle_sort(col);
            }
        })
        .build_native_virtual_rows(
            count,
            move |_st: &NanoMonitorState, i| match &keys_arc[i] {
                FlatGroupedRow::Leaf { key, .. } | FlatGroupedRow::Group { key, .. } => {
                    Cow::Owned(key.clone())
                }
            },
            move |st: &NanoMonitorState, i| match &build_arc[i] {
                FlatGroupedRow::Leaf { proc_idx, depth, .. } => (
                    build_leaf_outline_node(st, &st.processes[*proc_idx], &pal_owned, &theme_owned),
                    *depth,
                    false,
                ),
                FlatGroupedRow::Group {
                    name,
                    proc_indices,
                    expanded,
                    ..
                } => {
                    let items: Vec<&MonitorProcessItem> = proc_indices
                        .iter()
                        .filter_map(|&pi| st.processes.get(pi))
                        .collect();
                    (
                        build_app_group_row(st, name, &items, *expanded, &pal_owned, &theme_owned),
                        0,
                        true,
                    )
                }
            },
            theme,
        )
}

fn build_app_group_row(
    s: &NanoMonitorState,
    group_name: &str,
    items: &[&MonitorProcessItem],
    expanded: bool,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> MacOutlineNode {
    let sum_cpu: f32 = items.iter().map(|p| p.cpu_percent).sum();
    let sum_mem: u64 = items.iter().map(|p| p.memory_working_set_bytes).sum();
    let sum_disk: u64 = items.iter().map(|p| p.disk_read_bps.saturating_add(p.disk_write_bps)).sum();
    let sum_gpu: f32 = items.iter().map(|p| p.gpu_percent).sum();
    let sum_net: u64 = items.iter().map(|p| p.net_recv_bps.saturating_add(p.net_sent_bps)).sum();

    let heat = s.heat_shading;
    let group_badge = text(MonitorLabel::BadgeAppGroup.text(s.locale))
        .font(MacTypography::single_line(MacTextRole::Caption2, false))
        .color(pal.text_tertiary);
    let cells = vec![
        heat_cell(format_percent(sum_cpu), sum_cpu as f64, 15.0, 30.0, heat, false, pal),
        heat_cell(format_bytes(sum_mem), (sum_mem / MIB) as f64, 1500.0, 3000.0, heat, false, pal),
        heat_cell(format_rate_bps(sum_disk), (sum_disk / MIB) as f64, 15.0, 40.0, heat, false, pal),
        heat_cell(format_percent(sum_gpu), sum_gpu as f64, 10.0, 20.0, heat, false, pal),
        heat_cell(format_rate_bps(sum_net), (sum_net / KIB) as f64, 500.0, 1200.0, heat, false, pal),
        MacTableCell::slot(group_badge),
    ];

    let toggle_key_a = group_name.to_owned();
    let toggle_key_b = group_name.to_owned();
    MacOutlineNode::new(
        format!("proc-group-{group_name}"),
        format!("{group_name} ({})", items.len()),
    )
    .thumbnail(process_icon_slot(s, items[0], theme))
    .cells(cells)
    .expanded(expanded)
    .on_select(move |state: &mut NanoMonitorState| {
        if !state.expanded_groups.remove(&toggle_key_a) {
            state.expanded_groups.insert(toggle_key_a.clone());
        }
    })
    .on_toggle(move |state: &mut NanoMonitorState| {
        if !state.expanded_groups.remove(&toggle_key_b) {
            state.expanded_groups.insert(toggle_key_b.clone());
        }
    })
}

fn build_leaf_outline_node(
    s: &NanoMonitorState,
    p: &MonitorProcessItem,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> MacOutlineNode {
    let selected = s.selected_pid.is_some_and(|(pid, _)| pid == p.pid);
    let pid = p.pid;
    let creation = p.creation_time_100ns;
    let cells = metric_cells_for_tab(s, p, pal, selected, theme);

    MacOutlineNode::new(format!("proc-node-{pid}"), p.name.clone())
        .thumbnail(process_icon_slot(s, p, theme))
        .cells(cells)
        .selected(selected)
        .on_select(move |state: &mut NanoMonitorState| {
            state.selected_pid = Some((pid, creation));
            state.context_menu = None;
            state.sync_frozen_order();
        })
        .on_secondary_press(move |state: &mut NanoMonitorState, pt: PointerPress, _tx: &mut Tx| {
            state.open_context_menu(pid, pt.x, pt.y);
        })
}

struct FlatTreeRow {
    proc_idx: usize,
    pid: u32,
    depth: usize,
    has_children: bool,
    expanded: bool,
    descendant_count: usize,
}

fn mark_collapsed_descendants(
    s: &NanoMonitorState,
    root_pid: u32,
    children_by_parent: &HashMap<u32, Vec<usize>>,
    visited: &mut HashSet<u32>,
) -> usize {
    let mut stack = vec![root_pid];
    let mut count = 0usize;
    while let Some(cur) = stack.pop() {
        if let Some(kids) = children_by_parent.get(&cur) {
            for &kid_idx in kids {
                let kid_pid = s.processes[kid_idx].pid;
                if visited.insert(kid_pid) {
                    count += 1;
                    stack.push(kid_pid);
                }
            }
        }
    }
    count
}

fn flatten_visible_tree_rows(s: &NanoMonitorState, row_indices: &[usize]) -> Vec<FlatTreeRow> {
    let visible_pids: HashSet<u32> = row_indices.iter().map(|&i| s.processes[i].pid).collect();
    let mut children_by_parent: HashMap<u32, Vec<usize>> = HashMap::new();
    let mut root_indices: Vec<usize> = Vec::new();
    for &idx in row_indices {
        let p = &s.processes[idx];
        if p.parent_pid != p.pid && visible_pids.contains(&p.parent_pid) {
            children_by_parent.entry(p.parent_pid).or_default().push(idx);
        } else {
            root_indices.push(idx);
        }
    }

    let force_expand_all = !s.search.text.trim().is_empty();
    let mut visited = HashSet::with_capacity(row_indices.len());
    let mut flat = Vec::with_capacity(row_indices.len());
    for root_idx in root_indices {
        flatten_tree_rec(
            s,
            root_idx,
            0,
            force_expand_all,
            &children_by_parent,
            &mut visited,
            &mut flat,
        );
    }
    // Cycle-safe fallback: if Windows PID reuse forms a parent-child cycle whose members were all
    // classified as non-roots, break the cycle deterministically so zero processes are dropped.
    if visited.len() < row_indices.len() {
        for &idx in row_indices {
            if !visited.contains(&s.processes[idx].pid) {
                flatten_tree_rec(
                    s,
                    idx,
                    0,
                    force_expand_all,
                    &children_by_parent,
                    &mut visited,
                    &mut flat,
                );
            }
        }
    }
    flat
}

fn build_tree_outline(
    s: &NanoMonitorState,
    row_indices: &[usize],
    columns: Vec<MacTableColumn>,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> El {
    let flat = flatten_visible_tree_rows(s, row_indices);

    let count = flat.len();
    let flat_arc = Arc::new(flat);
    let keys_arc = Arc::clone(&flat_arc);
    let build_arc = Arc::clone(&flat_arc);
    let pal_owned = *pal;
    let theme_owned = *theme;

    MacOutlineView::new()
        .key("monitor-proc-outline")
        .columns(columns)
        .sort(s.sort_col.id(), to_kit_dir(s.sort_dir))
        .row_height(ROW_HEIGHT_DIP)
        .first_column_inset(14.0)
        .window_active(s.window_active)
        .on_sort(|state: &mut NanoMonitorState, col_id: &str, _dir, _tx| {
            if let Some(col) = MonitorSortColumn::from_id(col_id) {
                state.toggle_sort(col);
            }
        })
        .build_native_virtual_rows(
            count,
            move |_st: &NanoMonitorState, i| Cow::Owned(format!("proc-node-{}", keys_arc[i].pid)),
            move |st: &NanoMonitorState, i| {
                let row_meta = &build_arc[i];
                let p = &st.processes[row_meta.proc_idx];
                let pid = p.pid;
                let mut node = build_leaf_outline_node(st, p, &pal_owned, &theme_owned)
                    .expanded(row_meta.expanded)
                    .on_toggle(move |state: &mut NanoMonitorState| {
                        if !state.collapsed_pids.remove(&pid) {
                            state.collapsed_pids.insert(pid);
                        }
                    });
                if row_meta.has_children && !row_meta.expanded && row_meta.descendant_count > 0 {
                    node.label = format!("{} ({})", p.name, row_meta.descendant_count);
                }
                (node, row_meta.depth, row_meta.has_children)
            },
            theme,
        )
}

fn flatten_tree_rec(
    s: &NanoMonitorState,
    proc_idx: usize,
    depth: usize,
    force_expand_all: bool,
    children_by_parent: &HashMap<u32, Vec<usize>>,
    visited: &mut HashSet<u32>,
    out: &mut Vec<FlatTreeRow>,
) {
    let pid = s.processes[proc_idx].pid;
    if !visited.insert(pid) {
        return;
    }
    let kids = children_by_parent.get(&pid);
    let has_children =
        kids.is_some_and(|list| list.iter().any(|&ki| !visited.contains(&s.processes[ki].pid)));
    let expanded = force_expand_all || !s.collapsed_pids.contains(&pid);
    let descendant_count = if has_children && !expanded {
        mark_collapsed_descendants(s, pid, children_by_parent, visited)
    } else {
        0
    };
    out.push(FlatTreeRow {
        proc_idx,
        pid,
        depth,
        has_children,
        expanded,
        descendant_count,
    });
    if expanded && let Some(list) = kids {
        for &kid_idx in list {
            if !visited.contains(&s.processes[kid_idx].pid) {
                flatten_tree_rec(
                    s,
                    kid_idx,
                    depth + 1,
                    force_expand_all,
                    children_by_parent,
                    visited,
                    out,
                );
            }
        }
    }
}

#[cfg(test)]
pub(super) fn test_flatten_visible_tree_rows(
    s: &NanoMonitorState,
    row_indices: &[usize],
) -> Vec<(u32, usize, bool, bool, usize)> {
    flatten_visible_tree_rows(s, row_indices)
        .into_iter()
        .map(|r| (r.pid, r.depth, r.has_children, r.expanded, r.descendant_count))
        .collect()
}

fn columns_for_tab(tab: MonitorTab, locale: nano_i18n::UiLocale) -> Vec<MacTableColumn> {
    let name_col = MacTableColumn::new(
        "name",
        if tab == MonitorTab::Processes {
            MonitorLabel::ColProcessOrApp.text(locale)
        } else {
            MonitorLabel::ColProcessName.text(locale)
        },
    )
    .flex(2.2)
    .sortable(true);
    let status_col = MacTableColumn::new("status", MonitorLabel::ColStatus.text(locale))
        .width(92.0)
        .align(Align::Start)
        .sortable(true);

    match tab {
        MonitorTab::Processes => vec![
            name_col,
            num_col("cpu", MonitorLabel::ColCpu.text(locale), 72.0),
            num_col("memory", MonitorLabel::ColMemory.text(locale), 86.0),
            num_col("disk_io", MonitorLabel::ColDiskIo.text(locale), 88.0),
            num_col("gpu", MonitorLabel::ColGpu.text(locale), 68.0),
            num_col("network_io", MonitorLabel::ColNetworkIo.text(locale), 84.0),
            status_col,
        ],
        MonitorTab::Cpu => vec![
            name_col,
            num_col("cpu", MonitorLabel::ColCpu.text(locale), 76.0),
            num_col("threads", MonitorLabel::ColThreads.text(locale), 62.0),
            MacTableColumn::new("affinity", MonitorLabel::ColAffinity.text(locale)).width(74.0),
            status_col,
        ],
        MonitorTab::Memory => vec![
            name_col,
            num_col("memory", MonitorLabel::ColPrivateMemory.text(locale), 96.0),
            num_col("commit", MonitorLabel::ColCommitSize.text(locale), 96.0),
            status_col,
        ],
        MonitorTab::Gpu => vec![
            name_col,
            num_col("gpu", MonitorLabel::ColGpu.text(locale), 74.0),
            num_col("vram", MonitorLabel::ColDedicatedVram.text(locale), 86.0),
            MacTableColumn::new("engine", MonitorLabel::ColGpuEngine.text(locale)).width(92.0),
        ],
        MonitorTab::Disk => vec![
            name_col,
            num_col("disk_io", MonitorLabel::ColDiskTotalIo.text(locale), 96.0),
            MacTableColumn::new("io_prio", MonitorLabel::ColIoPriority.text(locale)).width(84.0),
            status_col,
        ],
        MonitorTab::Network => vec![
            name_col,
            num_col("network_io", MonitorLabel::ColNetworkIo.text(locale), 96.0),
            num_col("pid", MonitorLabel::ColPid.text(locale), 68.0),
            status_col,
        ],
        _ => vec![
            name_col,
            num_col("cpu", MonitorLabel::ColCpu.text(locale), 76.0),
            num_col("memory", MonitorLabel::ColMemory.text(locale), 92.0),
            status_col,
        ],
    }
}

fn num_col(id: &str, title: &str, width: f32) -> MacTableColumn {
    MacTableColumn::new(id, title)
        .width(width)
        .align(Align::End)
        .sortable(true)
}

fn metric_cells_for_tab(
    s: &NanoMonitorState,
    p: &MonitorProcessItem,
    pal: &MonitorPalette,
    selected: bool,
    theme: &MacTheme,
) -> Vec<MacTableCell> {
    let heat = s.heat_shading;
    let status = MacTableCell::slot(build_status_badge(p, s.locale, pal, selected, theme));
    let disk_total = p.disk_read_bps.saturating_add(p.disk_write_bps);
    let net_total = p.net_recv_bps.saturating_add(p.net_sent_bps);

    match s.active_tab {
        MonitorTab::Processes => vec![
            heat_cell(format_percent(p.cpu_percent), p.cpu_percent as f64, 10.0, 20.0, heat, selected, pal),
            heat_cell(format_bytes(p.memory_working_set_bytes), (p.memory_working_set_bytes / MIB) as f64, 1000.0, 2000.0, heat, selected, pal),
            heat_cell(format_rate_bps(disk_total), (disk_total / MIB) as f64, 12.0, 30.0, heat, selected, pal),
            heat_cell(format_percent(p.gpu_percent), p.gpu_percent as f64, 8.0, 15.0, heat, selected, pal),
            heat_cell(format_rate_bps(net_total), (net_total / KIB) as f64, 300.0, 1000.0, heat, selected, pal),
            status,
        ],
        MonitorTab::Cpu => vec![
            heat_cell(format_percent(p.cpu_percent), p.cpu_percent as f64, 10.0, 20.0, heat, selected, pal),
            MacTableCell::tabular(p.threads.to_string()),
            MacTableCell::text(affinity_label(p)),
            status,
        ],
        MonitorTab::Memory => vec![
            heat_cell(format_bytes(p.memory_working_set_bytes), (p.memory_working_set_bytes / MIB) as f64, 1000.0, 2000.0, heat, selected, pal),
            MacTableCell::tabular(format_bytes(p.memory_private_bytes)),
            status,
        ],
        MonitorTab::Gpu => vec![
            heat_cell(format_percent(p.gpu_percent), p.gpu_percent as f64, 8.0, 15.0, heat, selected, pal),
            MacTableCell::tabular(format_bytes(p.gpu_vram_bytes)),
            MacTableCell::text(if p.gpu_engine.is_empty() { "—".to_owned() } else { p.gpu_engine.clone() }),
        ],
        MonitorTab::Disk => vec![
            heat_cell(format_rate_bps(disk_total), (disk_total / MIB) as f64, 12.0, 30.0, heat, selected, pal),
            MacTableCell::text(if p.io_priority.is_empty() { MonitorLabel::BadgeNormal.text(s.locale).to_owned() } else { p.io_priority.clone() }),
            status,
        ],
        MonitorTab::Network => vec![
            heat_cell(format_rate_bps(net_total), (net_total / KIB) as f64, 300.0, 1000.0, heat, selected, pal),
            MacTableCell::tabular(p.pid.to_string()),
            status,
        ],
        _ => vec![
            MacTableCell::tabular(format_percent(p.cpu_percent)),
            MacTableCell::tabular(format_bytes(p.memory_working_set_bytes)),
            status,
        ],
    }
}

fn heat_cell(
    label: String,
    val: f64,
    mid: f64,
    high: f64,
    enabled: bool,
    selected: bool,
    pal: &MonitorPalette,
) -> MacTableCell {
    if !enabled || val < mid {
        return MacTableCell::tabular(label);
    }
    let (bg, fg) = if val >= high {
        (pal.heat_high_bg, pal.heat_high_fg)
    } else {
        (pal.heat_mid_bg, pal.heat_mid_fg)
    };
    let ink = if selected { Color::WHITE } else { fg };
    let fill = if selected { Color::WHITE.alpha(0.18) } else { bg };

    MacTableCell::slot(
        row()
            .h(20.0)
            .px(6.0)
            .radius(5.0)
            .center_y()
            .fill(fill)
            .child(
                text(label)
                    .font(MacTypography::single_line(MacTextRole::Caption1, true).features("'tnum' 1"))
                    .color(ink),
            ),
    )
}

fn affinity_label(p: &MonitorProcessItem) -> String {
    if p.eco_qos {
        "E".to_owned()
    } else if let Some(mask) = p.affinity_mask {
        if mask & 0x00FF == 0 && mask != 0 {
            "E".to_owned()
        } else if mask & !0x00FF == 0 && mask != 0 {
            "P".to_owned()
        } else {
            "P+E".to_owned()
        }
    } else {
        "P+E".to_owned()
    }
}

fn process_icon_slot(s: &NanoMonitorState, p: &MonitorProcessItem, theme: &MacTheme) -> El {
    if let Some(key) = &p.icon_key
        && let Some(px) = s.icon_pixels.get(key)
    {
        return el()
            .size(16.0, 16.0)
            .radius(3.0)
            .clip_rounded(3.0)
            .pixels_fit(px, SurfaceFit::Fit)
            .a11y_hidden();
    }
    let glyph = if p.is_system {
        &MacIcon::GEAR
    } else {
        &MacIcon::CPU_CHIP
    };
    el().size(16.0, 16.0)
        .center()
        .a11y_hidden()
        .child(icon(glyph, 13.0).color(theme.palette().label_secondary))
}

fn build_status_badge(
    p: &MonitorProcessItem,
    locale: nano_i18n::UiLocale,
    pal: &MonitorPalette,
    selected: bool,
    theme: &MacTheme,
) -> El {
    let (label, glyph, fg, bg) = if p.suspended {
        (MonitorLabel::BadgeSuspended.text(locale), Some(&MacIcon::PAUSE_CIRCLE), pal.suspended_amber, pal.suspended_bg)
    } else if p.eco_qos {
        (MonitorLabel::BadgeEcoQos.text(locale), Some(&MacIcon::BOLT_ECO), pal.eco_qos_green, pal.eco_qos_bg)
    } else if p.access == MonitorAccessLevel::Restricted {
        (MonitorLabel::BadgeRestricted.text(locale), Some(&MacIcon::LOCK), pal.restricted_lock_fg, pal.restricted_lock_bg)
    } else if p.is_protected {
        (MonitorLabel::BadgeProtected.text(locale), Some(&MacIcon::LOCK), pal.restricted_lock_fg, pal.restricted_lock_bg)
    } else {
        return text(MonitorLabel::BadgeNormal.text(locale))
            .font(MacTypography::single_line(MacTextRole::Caption1, false))
            .color(if selected { Color::WHITE.alpha(0.82) } else { theme.palette().label_tertiary })
            .truncate();
    };

    let ink = if selected { Color::WHITE } else { fg };
    let pill_bg = if selected { Color::WHITE.alpha(0.18) } else { bg };

    let mut badge = row().h(18.0).px(6.0).gap(3.0).center_y().radius(9.0).fill(pill_bg);
    if let Some(g) = glyph {
        badge = badge.child(icon(g, 10.0).color(ink).a11y_hidden());
    }
    badge.child(
        text(label)
            .font(MacTypography::single_line(MacTextRole::Caption2, true))
            .color(ink)
            .truncate(),
    )
}

fn build_empty_state(message: &str, theme: &MacTheme) -> El {
    col()
        .key("monitor-proc-empty")
        .w_full()
        .grow(1.0)
        .center()
        .padding(24.0)
        .child(
            text(message)
                .font(MacTypography::style(MacTextRole::Subheadline, false))
                .color(theme.palette().label_secondary),
        )
}

const fn to_kit_dir(dir: SortDir) -> SortDirection {
    match dir {
        SortDir::Asc => SortDirection::Ascending,
        SortDir::Desc => SortDirection::Descending,
    }
}
