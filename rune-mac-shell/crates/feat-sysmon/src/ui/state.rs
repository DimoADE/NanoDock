//! Declarative state container, icon atlas cache, sorting/filtering, and anti-misclick order
//! freeze logic for NanoMonitor v2.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use macos_kit::containers::MacScrollState;
use rune::{Pixels, TextEdit};

use nano_i18n::UiLocale;
use shell_ui::state::load_straight_rgba;

#[cfg(any(test, feature = "dev-tooling"))]
use super::demo;
use super::model::{
    InspectorAccess, InspectorRequest, MonitorAccessLevel, MonitorAction, MonitorConfirmDialog,
    MonitorContextMenuState, MonitorGovernorViewData, MonitorInspectorState, MonitorPortItem, MonitorProcessItem,
    MonitorServiceItem, MonitorSortColumn, MonitorStartupItem, MonitorSystemMetrics, MonitorTab,
    ProcessFilterChip, ProcessViewMode, SortDir, TakeoverBadgeStatus,
};

const ONE_GIB: u64 = 1024 * 1024 * 1024;
const TEN_MIB: u64 = 10 * 1024 * 1024;

/// Complete pure-UI state for the standalone NanoMonitor v2 window.
pub struct NanoMonitorState {
    // Appearance
    pub locale: UiLocale,
    pub dark: bool,
    pub reduce_transparency: bool,
    pub reduce_motion: bool,
    pub tiled_sidebar: bool,
    pub window_active: bool,

    // Synced preferences
    pub sample_interval_ms: u32,
    pub paused: bool,
    pub highlight_single_core_spike: bool,
    pub confirm_before_kill: bool,
    pub show_system_processes: bool,
    pub show_bottom_charts: bool,

    // View interaction
    pub active_tab: MonitorTab,
    pub proc_view_mode: ProcessViewMode,
    /// Backwards-compatible mirror of `proc_view_mode == ProcessViewMode::Tree`.
    pub tree_mode: bool,
    pub proc_filter: ProcessFilterChip,
    pub heat_shading: bool,
    pub expanded_groups: HashSet<String>,
    pub device_drawer_open: bool,
    pub selected_disk_index: usize,
    pub selected_nic_index: usize,
    /// Service list filter (`0 = All`, `1 = Running`, `2 = Stopped`).
    pub service_filter: u8,
    pub sort_col: MonitorSortColumn,
    pub sort_dir: SortDir,
    pub search: TextEdit,
    pub selected_pid: Option<(u32, u64)>,
    pub expanded_pids: HashSet<u32>,
    pub collapsed_pids: HashSet<u32>,
    pub scroll_state: MacScrollState,
    pub services_scroll_state: MacScrollState,
    pub ports_scroll_state: MacScrollState,
    pub startup_scroll_state: MacScrollState,
    pub open_interval_popup: bool,
    pub hovered_action_bar: bool,

    // Anti-misclick sort-order freeze
    pub frozen_order: Option<Vec<u32>>,

    // Telemetry & management data
    pub metrics: MonitorSystemMetrics,
    pub processes: Vec<MonitorProcessItem>,
    pub startup_apps: Vec<MonitorStartupItem>,
    pub services: Vec<MonitorServiceItem>,
    pub ports: Vec<MonitorPortItem>,
    pub governor: MonitorGovernorViewData,
    pub inspector: MonitorInspectorState,

    // Argus-style Task Manager takeover status & modal
    pub takeover_status: TakeoverBadgeStatus,
    pub ifeo_enabled: bool,
    pub admin_authorized: bool,
    pub admin_pending: bool,
    pub admin_error: Option<String>,
    pub ctrl_shift_esc_hook_enabled: bool,
    pub takeover_modal_open: bool,

    // Reusable per-executable icon cache (prevents atlas leaks)
    pub icon_pixels: HashMap<String, Pixels>,

    // Transient overlays & feedback
    pub confirm_dialog: Option<MonitorConfirmDialog>,
    pub context_menu: Option<MonitorContextMenuState>,
    pub status_banner: Option<(String, bool)>,

    // Host callback bridge
    pub on_action: Option<Arc<dyn Fn(MonitorAction) + Send + Sync>>,
}

impl Default for NanoMonitorState {
    fn default() -> Self {
        Self {
            locale: UiLocale::ZhCn,
            dark: true,
            reduce_transparency: false,
            reduce_motion: false,
            tiled_sidebar: false,
            window_active: true,
            sample_interval_ms: 1000,
            paused: false,
            highlight_single_core_spike: true,
            confirm_before_kill: true,
            show_system_processes: true,
            show_bottom_charts: true,
            active_tab: MonitorTab::Overview,
            proc_view_mode: ProcessViewMode::Grouped,
            tree_mode: false,
            proc_filter: ProcessFilterChip::All,
            heat_shading: true,
            expanded_groups: HashSet::new(),
            device_drawer_open: true,
            selected_disk_index: 0,
            selected_nic_index: 0,
            service_filter: 0,
            sort_col: MonitorSortColumn::Cpu,
            sort_dir: SortDir::Desc,
            search: TextEdit::default(),
            selected_pid: None,
            expanded_pids: HashSet::new(),
            collapsed_pids: HashSet::new(),
            scroll_state: MacScrollState::new(),
            services_scroll_state: MacScrollState::new(),
            ports_scroll_state: MacScrollState::new(),
            startup_scroll_state: MacScrollState::new(),
            open_interval_popup: false,
            hovered_action_bar: false,
            frozen_order: None,
            metrics: MonitorSystemMetrics::default(),
            processes: Vec::new(),
            startup_apps: Vec::new(),
            services: Vec::new(),
            ports: Vec::new(),
            governor: MonitorGovernorViewData::default(),
            inspector: MonitorInspectorState::default(),
            takeover_status: TakeoverBadgeStatus::Inactive,
            ifeo_enabled: false,
            admin_authorized: false,
            admin_pending: false,
            admin_error: None,
            ctrl_shift_esc_hook_enabled: false,
            takeover_modal_open: false,
            icon_pixels: HashMap::new(),
            confirm_dialog: None,
            context_menu: None,
            status_banner: None,
            on_action: None,
        }
    }
}

impl NanoMonitorState {
    /// Builds a realistic v2 demo state for Studio specimens and offline `--snap` captures.
    #[cfg(any(test, feature = "dev-tooling"))]
    pub fn demo_state(locale: UiLocale, dark: bool, reduce_transparency: bool) -> Self {
        demo::demo_state(locale, dark, reduce_transparency)
    }

    pub(super) fn open_inspector(&mut self, pid: u32, creation_time_100ns: u64) {
        let process_name = self.processes
            .iter()
            .find(|p| p.pid == pid && p.creation_time_100ns == creation_time_100ns)
            .map(|p| p.name.clone())
            .unwrap_or_default();
        self.inspector = MonitorInspectorState {
            open: true,
            tab: self.inspector.tab,
            pid,
            creation_time_100ns,
            process_name,
            ..Default::default()
        };
        self.request_inspection(false);
    }

    pub fn sync_admin_authorization(&mut self, enabled: bool, pending: bool, error: Option<String>) {
        let changed = self.admin_authorized != enabled;
        self.admin_authorized = enabled;
        self.admin_pending = pending;
        self.admin_error = error;
        if changed && self.inspector.open {
            self.inspector.pending_request = None;
            self.request_inspection(false);
        }
    }

    pub(super) fn request_inspection(&mut self, elevated: bool) {
        // The host broadcasts results to every monitor window, including reopened panels.
        static NEXT_REQUEST: AtomicU64 = AtomicU64::new(1);
        let panel = &mut self.inspector;
        if !panel.open
            || panel.pending_request.is_some()
            || (elevated && !panel.access.can_authorize())
        {
            return;
        }
        let request = InspectorRequest {
            id: NEXT_REQUEST.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            pid: panel.pid,
            creation_time_100ns: panel.creation_time_100ns,
            elevated,
        };
        panel.pending_request = Some(request);
        if elevated {
            panel.access = InspectorAccess::Authorizing;
        } else {
            panel.loading = true;
            panel.access = InspectorAccess::Normal;
            panel.section_error = None;
        }
        self.emit(MonitorAction::InspectProcess(request));
    }

    /// Emits a [`MonitorAction`] to the `shell-app` host callback if registered.
    pub fn emit(&self, action: MonitorAction) {
        if let Some(cb) = &self.on_action {
            cb(action);
        }
    }

    /// Resolves the effective process view mode (honoring legacy `tree_mode = true` overrides).
    #[inline]
    pub fn effective_proc_view_mode(&self) -> ProcessViewMode {
        if self.tree_mode && self.proc_view_mode != ProcessViewMode::Tree {
            ProcessViewMode::Tree
        } else {
            self.proc_view_mode
        }
    }

    /// Switches the process presentation mode, keeping `tree_mode` synchronized.
    pub fn set_proc_view_mode(&mut self, mode: ProcessViewMode) {
        self.proc_view_mode = mode;
        self.tree_mode = mode == ProcessViewMode::Tree;
        self.emit(MonitorAction::SetProcessViewMode(mode));
        self.emit(MonitorAction::SetTreeMode(self.tree_mode));
    }

    /// Synchronizes `takeover_status` locally after user toggles in the Argus modal.
    pub fn sync_local_takeover_status(&mut self) {
        if self.ifeo_enabled {
            self.takeover_status = TakeoverBadgeStatus::FullIfeo;
        } else if self.ctrl_shift_esc_hook_enabled {
            self.takeover_status = TakeoverBadgeStatus::HotkeyOnly;
        } else {
            self.takeover_status = TakeoverBadgeStatus::Inactive;
        }
    }

    /// Inserts or updates a reusable GPU [`Pixels`] handle for `key` without leaking atlas slots.
    pub fn upsert_icon_rgba(&mut self, key: String, w: u32, h: u32, rgba: Vec<u8>) {
        if key.is_empty() || w == 0 || h == 0 || rgba.len() != (w as usize) * (h as usize) * 4 {
            return;
        }
        let pixels = self.icon_pixels.entry(key).or_default();
        let _ = load_straight_rgba(pixels, w, h, rgba);
    }

    /// Releases all cached process icon [`Pixels`] slots (called when the window closes).
    pub fn clear_icons(&mut self) {
        self.icon_pixels.clear();
    }

    /// Evicts icon cache entries no longer referenced by any active process row.
    pub fn prune_icons(&mut self) {
        let active: HashSet<&str> = self
            .processes
            .iter()
            .filter_map(|p| p.icon_key.as_deref())
            .collect();
        self.icon_pixels.retain(|k, _| active.contains(k.as_str()));
    }

    /// Returns `true` while row order must remain locked to prevent misclicks.
    #[inline]
    pub fn is_order_frozen(&self) -> bool {
        self.context_menu.is_some() || self.confirm_dialog.is_some() || self.hovered_action_bar
    }

    /// Captures or releases the frozen PID order whenever freeze conditions change.
    pub fn sync_frozen_order(&mut self) {
        if self.is_order_frozen() {
            if self.frozen_order.is_none() {
                let ordered: Vec<u32> = self
                    .filtered_sorted_processes()
                    .into_iter()
                    .map(|p| p.pid)
                    .collect();
                self.frozen_order = Some(ordered);
            }
        } else {
            self.frozen_order = None;
        }
    }

    /// Switches sidebar tab and updates default sort column for hardware device tabs.
    pub fn select_tab(&mut self, tab: MonitorTab) {
        self.active_tab = tab;
        self.open_interval_popup = false;
        self.context_menu = None;
        if tab.is_device_tab() {
            self.sort_col = tab.default_sort_column();
            self.sort_dir = SortDir::Desc;
        }
        self.sync_frozen_order();
        self.emit(MonitorAction::SelectTab(tab));
    }

    /// Toggles sort column or direction and refreshes frozen order if unlocked.
    pub fn toggle_sort(&mut self, col: MonitorSortColumn) {
        if self.sort_col == col {
            self.sort_dir = self.sort_dir.toggle();
        } else {
            self.sort_col = col;
            self.sort_dir = if col == MonitorSortColumn::Name {
                SortDir::Asc
            } else {
                SortDir::Desc
            };
        }
        self.frozen_order = None;
    }

    /// Updates hover state over destructive toolbar actions and freezes/unfreezes row order.
    pub fn set_action_bar_hovered(&mut self, hovered: bool) {
        if self.hovered_action_bar != hovered {
            self.hovered_action_bar = hovered;
            self.sync_frozen_order();
        }
    }

    /// Returns the currently selected process item if still alive in `self.processes`.
    pub fn selected_process(&self) -> Option<&MonitorProcessItem> {
        let (pid, creation) = self.selected_pid?;
        self.processes
            .iter()
            .find(|p| p.pid == pid && (creation == 0 || p.creation_time_100ns == creation))
    }

    /// Counts direct and transitive descendant processes for `root_pid`.
    pub fn count_descendants(&self, root_pid: u32) -> usize {
        let mut children_map: HashMap<u32, Vec<u32>> = HashMap::new();
        for p in &self.processes {
            if p.parent_pid != p.pid {
                children_map.entry(p.parent_pid).or_default().push(p.pid);
            }
        }
        let mut visited = HashSet::new();
        visited.insert(root_pid);
        let mut stack = vec![root_pid];
        let mut count = 0usize;
        while let Some(cur) = stack.pop() {
            if let Some(kids) = children_map.get(&cur) {
                for &kid in kids {
                    if visited.insert(kid) {
                        count += 1;
                        stack.push(kid);
                    }
                }
            }
        }
        count
    }

    /// Opens the confirmation modal or directly terminates if `confirm_before_kill` is disabled.
    pub fn request_terminate(&mut self, pid: u32, creation_time_100ns: u64, kill_tree: bool) {
        let Some(proc_item) = self.processes.iter().find(|p| p.pid == pid).cloned() else {
            return;
        };
        if proc_item.is_protected || proc_item.is_self {
            return;
        }
        self.context_menu = None;
        if self.confirm_before_kill {
            let child_count = if kill_tree {
                self.count_descendants(pid)
            } else {
                0
            };
            self.confirm_dialog = Some(MonitorConfirmDialog {
                pid,
                creation_time_100ns,
                process_name: proc_item.name,
                kill_tree,
                child_count,
            });
            self.sync_frozen_order();
        } else if kill_tree {
            self.emit(MonitorAction::ForceQuitProcessTree {
                root_pid: pid,
                creation_time_100ns,
            });
        } else {
            self.emit(MonitorAction::ForceQuitProcess {
                pid,
                creation_time_100ns,
            });
        }
    }

    /// Opens the right-click context menu for a process row and freezes row order.
    pub fn open_context_menu(&mut self, pid: u32, x_dip: f32, y_dip: f32) {
        let Some(p) = self.processes.iter().find(|item| item.pid == pid).cloned() else {
            return;
        };
        self.selected_pid = Some((p.pid, p.creation_time_100ns));
        self.open_interval_popup = false;
        self.context_menu = Some(MonitorContextMenuState {
            pid: p.pid,
            creation_time_100ns: p.creation_time_100ns,
            process_name: p.name,
            x_dip,
            y_dip,
            is_protected: p.is_protected,
            is_self: p.is_self,
            eco_qos: p.eco_qos,
            suspended: p.suspended,
            has_exe_path: p.exe_path.is_some(),
        });
        self.sync_frozen_order();
    }

    /// Dismisses topmost transient overlays in strict priority order:
    /// `context_menu` -> `open_interval_popup` -> `confirm_dialog` -> `takeover_modal` -> `inspector`.
    pub fn dismiss_topmost_overlay(&mut self) -> bool {
        if self.context_menu.take().is_some() {
            self.sync_frozen_order();
            return true;
        }
        if self.open_interval_popup {
            self.open_interval_popup = false;
            return true;
        }
        if self.confirm_dialog.take().is_some() {
            self.sync_frozen_order();
            return true;
        }
        if self.takeover_modal_open {
            self.takeover_modal_open = false;
            return true;
        }
        if self.inspector.open {
            self.inspector.open = false;
            self.emit(MonitorAction::CloseInspector);
            return true;
        }
        false
    }

    /// Returns indices into `self.processes` matching active filters and sort order.
    pub fn filtered_sorted_process_indices(&self) -> Vec<usize> {
        let query = self.search.text.trim().to_ascii_lowercase();
        let apply_chip = self.active_tab == MonitorTab::Processes;
        let mut indices: Vec<usize> = self
            .processes
            .iter()
            .enumerate()
            .filter(|(_, p)| p.pid != 0 && !p.name.eq_ignore_ascii_case("System Idle Process"))
            .filter(|(_, p)| self.show_system_processes || !p.is_system)
            .filter(|(_, p)| !apply_chip || matches_filter_chip(p, self.proc_filter))
            .filter(|(_, p)| matches_process_query(p, &query))
            .map(|(i, _)| i)
            .collect();

        if let Some(frozen) = &self.frozen_order {
            let order_index: HashMap<u32, usize> = frozen
                .iter()
                .enumerate()
                .map(|(idx, &pid)| (pid, idx))
                .collect();
            indices.sort_by(|&ai, &bi| {
                let a = &self.processes[ai];
                let b = &self.processes[bi];
                let ia = order_index.get(&a.pid).copied().unwrap_or(usize::MAX);
                let ib = order_index.get(&b.pid).copied().unwrap_or(usize::MAX);
                ia.cmp(&ib).then_with(|| a.pid.cmp(&b.pid))
            });
            return indices;
        }

        let col = self.sort_col;
        let dir = self.sort_dir;
        indices.sort_by(|&ai, &bi| compare_processes(&self.processes[ai], &self.processes[bi], col, dir));
        indices
    }

    /// Returns filtered and sorted processes, honoring `frozen_order` while order is locked.
    pub fn filtered_sorted_processes(&self) -> Vec<&MonitorProcessItem> {
        self.filtered_sorted_process_indices()
            .into_iter()
            .map(|i| &self.processes[i])
            .collect()
    }

    /// Returns indices into `self.startup_apps` filtered by the toolbar search query.
    pub fn filtered_startup_app_indices(&self) -> Vec<usize> {
        let query = self.search.text.trim().to_ascii_lowercase();
        self.startup_apps
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                query.is_empty()
                    || contains_ascii_ignore_case(&item.name, &query)
                    || contains_ascii_ignore_case(&item.publisher, &query)
                    || contains_ascii_ignore_case(&item.source_label, &query)
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// Returns startup applications filtered by the toolbar search query.
    pub fn filtered_startup_apps(&self) -> Vec<&MonitorStartupItem> {
        self.filtered_startup_app_indices()
            .into_iter()
            .map(|i| &self.startup_apps[i])
            .collect()
    }

    /// Returns indices into `self.services` filtered by status chip and search query.
    pub fn filtered_service_indices(&self) -> Vec<usize> {
        let query = self.search.text.trim().to_ascii_lowercase();
        self.services
            .iter()
            .enumerate()
            .filter(|(_, svc)| match self.service_filter {
                1 => svc.status.eq_ignore_ascii_case("running"),
                2 => svc.status.eq_ignore_ascii_case("stopped"),
                _ => true,
            })
            .filter(|(_, svc)| {
                query.is_empty()
                    || contains_ascii_ignore_case(&svc.name, &query)
                    || contains_ascii_ignore_case(&svc.display_name, &query)
                    || (svc.pid > 0 && svc.pid.to_string().contains(&query))
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// Returns Windows services filtered by status chip (`0=All, 1=Running, 2=Stopped`) and search.
    pub fn filtered_services(&self) -> Vec<&MonitorServiceItem> {
        self.filtered_service_indices()
            .into_iter()
            .map(|i| &self.services[i])
            .collect()
    }

    /// Returns indices into `self.ports` filtered by the toolbar search query.
    pub fn filtered_port_indices(&self) -> Vec<usize> {
        let query = self.search.text.trim().to_ascii_lowercase();
        self.ports
            .iter()
            .enumerate()
            .filter(|(_, port)| {
                query.is_empty()
                    || port.local_port.to_string().contains(&query)
                    || port.remote_port.to_string().contains(&query)
                    || port.pid.to_string().contains(&query)
                    || contains_ascii_ignore_case(&port.process_name, &query)
                    || contains_ascii_ignore_case(&port.protocol, &query)
                    || contains_ascii_ignore_case(&port.local_addr, &query)
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// Returns ports filtered by the toolbar search query.
    pub fn filtered_ports(&self) -> Vec<&MonitorPortItem> {
        self.filtered_port_indices()
            .into_iter()
            .map(|i| &self.ports[i])
            .collect()
    }
}

fn matches_filter_chip(p: &MonitorProcessItem, chip: ProcessFilterChip) -> bool {
    match chip {
        ProcessFilterChip::All => true,
        ProcessFilterChip::AppsOnly => !p.is_system,
        ProcessFilterChip::Heavy => {
            p.cpu_percent >= 5.0
                || p.memory_working_set_bytes >= ONE_GIB
                || p.gpu_percent >= 5.0
                || (p.disk_read_bps + p.disk_write_bps) >= TEN_MIB
        }
        ProcessFilterChip::EcoMode => p.eco_qos,
    }
}

fn matches_process_query(p: &MonitorProcessItem, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    if contains_ascii_ignore_case(&p.name, query)
        || contains_ascii_ignore_case(&p.app_group, query)
        || p.pid.to_string().contains(query)
    {
        return true;
    }
    if let Some(exe) = &p.exe_path
        && contains_ascii_ignore_case(exe, query)
    {
        return true;
    }
    false
}

fn process_status_rank(p: &MonitorProcessItem) -> u8 {
    if p.suspended {
        4
    } else if p.eco_qos {
        3
    } else if p.access == MonitorAccessLevel::Restricted {
        2
    } else if p.is_protected {
        1
    } else {
        0
    }
}

fn compare_processes(
    a: &MonitorProcessItem,
    b: &MonitorProcessItem,
    col: MonitorSortColumn,
    dir: SortDir,
) -> Ordering {
    let base = match col {
        MonitorSortColumn::Name => cmp_ascii_ignore_case(&a.name, &b.name),
        MonitorSortColumn::Pid => a.pid.cmp(&b.pid),
        MonitorSortColumn::Cpu => cmp_f32(a.cpu_percent, b.cpu_percent),
        MonitorSortColumn::Memory => a.memory_working_set_bytes.cmp(&b.memory_working_set_bytes),
        MonitorSortColumn::Gpu => cmp_f32(a.gpu_percent, b.gpu_percent),
        MonitorSortColumn::DiskIo => (a.disk_read_bps + a.disk_write_bps)
            .cmp(&(b.disk_read_bps + b.disk_write_bps)),
        MonitorSortColumn::NetworkIo => {
            (a.net_recv_bps + a.net_sent_bps).cmp(&(b.net_recv_bps + b.net_sent_bps))
        }
        MonitorSortColumn::Threads => a.threads.cmp(&b.threads),
        MonitorSortColumn::Status => process_status_rank(a).cmp(&process_status_rank(b)),
    };
    let oriented = match dir {
        SortDir::Asc => base,
        SortDir::Desc => base.reverse(),
    };
    oriented.then_with(|| a.pid.cmp(&b.pid))
}

fn cmp_f32(a: f32, b: f32) -> Ordering {
    let na = if a.is_finite() { a } else { 0.0 };
    let nb = if b.is_finite() { b } else { 0.0 };
    na.partial_cmp(&nb).unwrap_or(Ordering::Equal)
}

#[inline]
fn cmp_ascii_ignore_case(a: &str, b: &str) -> Ordering {
    for (ba, bb) in a.bytes().zip(b.bytes()) {
        let ord = ba.to_ascii_lowercase().cmp(&bb.to_ascii_lowercase());
        if ord != Ordering::Equal {
            return ord;
        }
    }
    a.len().cmp(&b.len())
}

#[inline]
fn contains_ascii_ignore_case(haystack: &str, needle_lower: &str) -> bool {
    let needle = needle_lower.as_bytes();
    if needle.is_empty() {
        return true;
    }
    let hay = haystack.as_bytes();
    if hay.len() < needle.len() {
        return false;
    }
    hay.windows(needle.len())
        .any(|w| w.iter().zip(needle).all(|(&a, &b)| a.to_ascii_lowercase() == b))
}
