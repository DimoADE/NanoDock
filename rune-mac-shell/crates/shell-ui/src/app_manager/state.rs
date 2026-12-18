//! Pure declarative state container, filtering/sorting helpers, optimistic transitions, and
//! keyboard shortcuts for NanoAppManager.

use std::cmp::Ordering;
use std::sync::Arc;
use std::sync::atomic::AtomicU32;

use rune::{Key, Mods, TextEdit};

use crate::UiLocale;

use super::i18n::app_mgr_strings;
use super::model::{
    APPMGR_LIST_WIDTH_DIP, AppDetailTab, AppEntry, AppFilter, AppMgrAction, AppMgrActionCallback,
    AppMgrNav, AppMgrPopupMenu, AppMgrPreferences, AppMgrSheet, AppMgrWindowControl,
    AppMgrWindowControlCallback, AppPermissionRecord, AppSortMode, DataPathKind,
    LeftoverConfidence, LeftoverItem, MigrateSheetState, MigrationDriveOption, PermissionKind,
    PrivacyPageFilter, QuarantineBatch, QuarantineItem, StartupSource, UninstallMode,
    UninstallStep, UninstallWizardState, format_mb,
};

/// Complete pure-UI state for the standalone NanoAppManager window.
pub struct NanoAppManagerState {
    pub locale: UiLocale,
    pub dark: bool,
    pub reduce_transparency: bool,
    pub reduce_motion: bool,
    pub tiled_sidebar: bool,
    pub window_active: bool,

    pub nav: AppMgrNav,
    pub app_filter: AppFilter,
    pub sort_mode: AppSortMode,
    pub open_menu: Option<AppMgrPopupMenu>,
    pub search: TextEdit,
    pub search_focus_requested: bool,

    pub selected_app_id: String,
    pub detail_tab: AppDetailTab,
    pub list_width_dip: f32,
    pub list_drag_start_w: Option<f32>,
    pub batch_mode: bool,
    pub batch_selected_ids: Vec<String>,

    pub startup_source_filter: Option<StartupSource>,
    pub privacy_filter: PrivacyPageFilter,

    pub apps: Vec<AppEntry>,
    pub migration_volumes: Vec<MigrationDriveOption>,
    pub quarantine: Vec<QuarantineBatch>,
    pub prefs: AppMgrPreferences,
    pub sheet: AppMgrSheet,
    pub toast_message: Option<String>,

    pub on_action: Option<AppMgrActionCallback>,
    pub on_window_control: Option<AppMgrWindowControlCallback>,
    pub list_scroll_offset: f32,
    #[doc(hidden)]
    pub list_scroll_y_bits: Arc<AtomicU32>,
    #[doc(hidden)]
    pub list_viewport_h_bits: Arc<AtomicU32>,
}

impl Default for NanoAppManagerState {
    fn default() -> Self {
        Self {
            locale: UiLocale::ZhCn,
            dark: false,
            reduce_transparency: false,
            reduce_motion: false,
            tiled_sidebar: false,
            window_active: true,
            nav: AppMgrNav::Apps,
            app_filter: AppFilter::All,
            sort_mode: AppSortMode::Size,
            open_menu: None,
            search: TextEdit::default(),
            search_focus_requested: false,
            selected_app_id: String::new(),
            detail_tab: AppDetailTab::Overview,
            list_width_dip: APPMGR_LIST_WIDTH_DIP,
            list_drag_start_w: None,
            batch_mode: false,
            batch_selected_ids: Vec::new(),
            startup_source_filter: None,
            privacy_filter: PrivacyPageFilter::All,
            apps: Vec::new(),
            migration_volumes: Vec::new(),
            quarantine: Vec::new(),
            prefs: AppMgrPreferences::default(),
            sheet: AppMgrSheet::None,
            toast_message: None,
            on_action: None,
            on_window_control: None,
            list_scroll_offset: 0.0,
            list_scroll_y_bits: Arc::new(AtomicU32::new(0)),
            list_viewport_h_bits: Arc::new(AtomicU32::new(0)),
        }
    }
}

impl NanoAppManagerState {
    pub fn emit(&self, action: AppMgrAction) {
        if let Some(cb) = &self.on_action { cb(action); }
    }

    pub fn emit_window_control(&self, control: AppMgrWindowControl) {
        if let Some(cb) = &self.on_window_control { cb(control); }
    }

    pub fn dismiss_menus(&mut self) { self.open_menu = None; }

    pub fn select_nav(&mut self, nav: AppMgrNav) {
        self.dismiss_menus();
        self.nav = nav;
        self.emit(AppMgrAction::SelectNav(nav));
    }

    pub fn selected_app(&self) -> Option<&AppEntry> {
        self.apps.iter().find(|a| a.id == self.selected_app_id).or_else(|| self.apps.first())
    }

    pub fn filter_count(&self, filter: AppFilter) -> usize {
        self.apps.iter().filter(|a| matches_app_filter(a, filter)).count()
    }

    pub fn filtered_apps(&self) -> Vec<&AppEntry> {
        let q = self.search.text.trim().to_lowercase();
        let mut list: Vec<&AppEntry> = self
            .apps
            .iter()
            .filter(|a| matches_app_filter(a, self.app_filter) && (q.is_empty() || matches_search_query(a, &q)))
            .collect();
        list.sort_by(|a, b| compare_apps(a, b, self.sort_mode));
        list
    }

    pub fn total_reclaimable_cache_mb(&self) -> u64 { self.apps.iter().map(|a| a.cache_mb).sum() }

    pub fn broken_app_count(&self) -> usize { self.apps.iter().filter(|a| a.broken).count() }

    pub fn enabled_startup_count(&self) -> usize {
        self.apps.iter().flat_map(|a| a.startup_items.iter()).filter(|s| s.enabled).count()
    }

    pub fn total_startup_count(&self) -> usize { self.apps.iter().map(|a| a.startup_items.len()).sum() }

    pub fn privacy_alert_count(&self) -> usize {
        let live: usize = self.apps.iter().flat_map(|a| a.permissions.iter()).filter(|p| p.live).count();
        live + self.apps.iter().filter(|a| a.firewall_blocked).count()
    }

    pub fn has_live_privacy(&self) -> bool { self.apps.iter().any(AppEntry::has_live_privacy) }

    pub fn total_quarantine_mb(&self) -> u64 { self.quarantine.iter().map(|q| q.size_mb).sum() }

    pub fn is_batch_selected(&self, app_id: &str) -> bool {
        self.batch_selected_ids.iter().any(|id| id == app_id)
    }

    pub fn toggle_batch_selected(&mut self, app_id: &str) {
        if let Some(pos) = self.batch_selected_ids.iter().position(|id| id == app_id) {
            self.batch_selected_ids.remove(pos);
        } else {
            self.batch_selected_ids.push(app_id.to_owned());
        }
    }

    pub fn clean_app_cache(&mut self, app_id: &str) {
        if let Some(app) = self.apps.iter_mut().find(|a| a.id == app_id) {
            let freed = app.cache_mb;
            app.cache_mb = 0;
            for dp in &mut app.data_paths {
                if dp.kind == DataPathKind::Cache { dp.size_mb = 0; }
            }
            if freed > 0 { self.toast_message = Some(format!("{} · {}", app.name, format_mb(freed))); }
        }
        self.emit(AppMgrAction::CleanAppCache(app_id.to_owned()));
    }

    pub fn clean_all_caches(&mut self) {
        let mut freed = 0u64;
        for app in &mut self.apps {
            freed = freed.saturating_add(app.cache_mb);
            app.cache_mb = 0;
            for dp in &mut app.data_paths {
                if dp.kind == DataPathKind::Cache { dp.size_mb = 0; }
            }
        }
        if freed > 0 { self.toast_message = Some(format_mb(freed)); }
        self.emit(AppMgrAction::CleanAllCaches);
    }

    pub fn toggle_all_app_startup(&mut self, app_id: &str) {
        let next = self.apps.iter().find(|a| a.id == app_id).is_some_and(|a| !a.has_enabled_startup());
        if let Some(app) = self.apps.iter_mut().find(|a| a.id == app_id) {
            for item in &mut app.startup_items { item.enabled = next; }
        }
        self.emit(AppMgrAction::ToggleAllAppStartup { app_id: app_id.to_owned(), enabled: next });
    }

    pub fn toggle_startup_item(&mut self, item_id: &str) {
        let mut next = false;
        for app in &mut self.apps {
            if let Some(item) = app.startup_items.iter_mut().find(|s| s.id == item_id) {
                item.enabled = !item.enabled;
                next = item.enabled;
                break;
            }
        }
        self.emit(AppMgrAction::ToggleStartupItem { item_id: item_id.to_owned(), enabled: next });
    }

    pub fn toggle_run_as_admin(&mut self, app_id: &str) {
        let mut enabled = false;
        if let Some(app) = self.apps.iter_mut().find(|a| a.id == app_id) {
            app.run_as_admin = !app.run_as_admin;
            enabled = app.run_as_admin;
        }
        self.emit(AppMgrAction::ToggleRunAsAdmin { app_id: app_id.to_owned(), enabled });
    }

    pub fn toggle_firewall(&mut self, app_id: &str) {
        let mut blocked = false;
        if let Some(app) = self.apps.iter_mut().find(|a| a.id == app_id) {
            app.firewall_blocked = !app.firewall_blocked;
            blocked = app.firewall_blocked;
        }
        self.emit(AppMgrAction::ToggleFirewallBlock { app_id: app_id.to_owned(), blocked });
    }

    pub fn toggle_permission(&mut self, app_id: &str, kind: PermissionKind) {
        let s = app_mgr_strings(self.locale);
        let mut allowed = false;
        if let Some(app) = self.apps.iter_mut().find(|a| a.id == app_id) {
            if let Some(perm) = app.permissions.iter_mut().find(|p| p.kind == kind) {
                perm.allowed = !perm.allowed;
                allowed = perm.allowed;
                perm.status_label = if allowed { s.perm_allowed } else { s.perm_denied }.to_owned();
            } else {
                // Optimistically create record (e.g. toggling Notifications or a UWP capability).
                let default_allowed = kind == PermissionKind::Notifications;
                allowed = !default_allowed;
                app.permissions.push(AppPermissionRecord {
                    kind,
                    label: s.permission_label(kind).to_owned(),
                    status_label: if allowed { s.perm_allowed } else { s.perm_denied }.to_owned(),
                    last_used: "—".to_owned(),
                    live: false,
                    toggleable: true,
                    allowed,
                });
            }
        }
        self.emit(AppMgrAction::TogglePermission { app_id: app_id.to_owned(), kind, allowed });
    }

    pub fn kill_all_processes(&mut self, app_id: &str) {
        if let Some(app) = self.apps.iter_mut().find(|a| a.id == app_id) {
            app.processes.clear();
            for p in &mut app.permissions { p.live = false; }
        }
        self.emit(AppMgrAction::KillAllAppProcesses(app_id.to_owned()));
    }

    pub fn open_uninstall_wizard(&mut self, app_id: &str, mode: UninstallMode) {
        self.dismiss_menus();
        let Some(app) = self.apps.iter().find(|a| a.id == app_id).cloned() else { return };
        let has_locks = !app.processes.is_empty();
        self.sheet = AppMgrSheet::Uninstall(build_initial_wizard(&app, mode, has_locks));
        self.emit(AppMgrAction::OpenUninstallWizard { app_id: app_id.to_owned(), mode });
    }

    pub fn open_migrate_sheet(&mut self, app_id: &str) {
        self.dismiss_menus();
        let Some(app) = self.apps.iter().find(|a| a.id == app_id).cloned() else { return };
        let src = app
            .data_paths
            .iter()
            .find(|d| d.kind == DataPathKind::Data)
            .map(|d| d.path.clone())
            .unwrap_or_else(|| app.install_dir.clone());
        let folder_slug: String = app
            .name
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        let folder_slug = if folder_slug.is_empty() { app.id.clone() } else { folder_slug };
        let volumes = if self.migration_volumes.is_empty() {
            default_fallback_volumes()
        } else {
            self.migration_volumes.clone()
        };
        let src_drive = src.chars().next().map(|c| c.to_ascii_uppercase());
        let selected_vol = volumes
            .iter()
            .find(|v| v.drive_letter.chars().next().map(|c| c.to_ascii_uppercase()) != src_drive)
            .or_else(|| volumes.first())
            .cloned()
            .unwrap_or_else(|| MigrationDriveOption {
                drive_letter: "C".into(),
                root_path: r"C:\".into(),
                label: String::new(),
                free_mb: 120 * 1024,
                total_mb: 512 * 1024,
                is_system_drive: true,
            });
        let s = app_mgr_strings(self.locale);
        let dst = build_migration_target_path(&selected_vol.drive_letter, &folder_slug);
        let target_free_label = format!("{}{}", s.free_space_prefix, format_mb(selected_vol.free_mb));
        self.sheet = AppMgrSheet::Migrate(MigrateSheetState {
            app_id: app.id.clone(),
            folder_slug,
            volumes,
            selected_drive: selected_vol.drive_letter,
            source_path: src,
            target_path: dst,
            data_mb: app.data_mb,
            target_free_label,
            completed_stages: 0,
            running: false,
            done: false,
        });
        self.emit(AppMgrAction::OpenMigrateSheet(app.id));
    }

    pub fn select_migration_drive(&mut self, drive_letter: &str) {
        let s = app_mgr_strings(self.locale);
        let AppMgrSheet::Migrate(ref mut mig) = self.sheet else { return };
        if mig.running {
            return;
        }
        let Some(vol) = mig
            .volumes
            .iter()
            .find(|v| v.drive_letter.eq_ignore_ascii_case(drive_letter))
            .cloned()
        else {
            return;
        };
        mig.selected_drive = vol.drive_letter.clone();
        mig.target_path = build_migration_target_path(&vol.drive_letter, &mig.folder_slug);
        mig.target_free_label = format!("{}{}", s.free_space_prefix, format_mb(vol.free_mb));
    }

    pub fn commit_wizard_quarantine(&mut self) {
        let AppMgrSheet::Uninstall(ref mut wiz) = self.sheet else { return };
        let app_id = wiz.app_id.clone();
        let selected: Vec<LeftoverItem> = wiz.selected_items().cloned().collect();
        let freed_mb: u64 = selected.iter().map(|i| i.size_mb).sum();
        let ids: Vec<String> = selected.iter().map(|i| i.id.clone()).collect();
        let app_name = self
            .apps
            .iter()
            .find(|a| a.id == app_id)
            .map(|a| a.name.clone())
            .unwrap_or_else(|| app_id.clone());
        let reg_count = selected.iter().filter(|i| i.is_registry).count();
        self.quarantine.insert(
            0,
            QuarantineBatch {
                id: format!("q-{}", self.quarantine.len() + 1),
                app_name,
                time_label: "刚刚".into(),
                days_left: 30,
                size_mb: freed_mb,
                file_count: selected.len().saturating_sub(reg_count),
                registry_count: reg_count.max(1),
                expanded: true,
                items: selected
                    .into_iter()
                    .map(|i| QuarantineItem {
                        path: i.path, size_mb: i.size_mb, reason: i.reason, is_registry: i.is_registry,
                    })
                    .collect(),
            },
        );
        wiz.freed_mb = freed_mb;
        wiz.step = UninstallStep::Complete;
        self.emit(AppMgrAction::WizardCommitQuarantine { app_id, leftover_ids: ids });
    }
}

/// Global keyboard shortcut handler (`Escape`, `Ctrl+F`, `F5`).
pub fn handle_app_manager_key_shortcut(state: &mut NanoAppManagerState, key: &Key, mods: Mods) -> bool {
    if *key == Key::Escape {
        if state.open_menu.take().is_some() { return true; }
        if state.sheet != AppMgrSheet::None {
            state.sheet = AppMgrSheet::None;
            state.emit(AppMgrAction::DismissSheet);
            return true;
        }
        if !state.search.text.is_empty() {
            state.search = TextEdit::default();
            state.emit(AppMgrAction::SetSearchQuery(String::new()));
            return true;
        }
        return false;
    }
    if state.sheet != AppMgrSheet::None { return false; }
    if (mods.ctrl || mods.cmd) && !mods.alt && matches!(key, Key::Command('f' | 'F')) {
        state.dismiss_menus();
        state.nav = AppMgrNav::Apps;
        state.search_focus_requested = true;
        return true;
    }
    if *key == Key::Function(5) {
        state.dismiss_menus();
        state.emit(AppMgrAction::RefreshInventory);
        return true;
    }
    false
}

fn matches_app_filter(app: &AppEntry, filter: AppFilter) -> bool {
    match filter {
        AppFilter::All => true,
        AppFilter::Running => app.is_running(),
        AppFilter::Large => app.total_mb() >= 1024,
        AppFilter::Startup => app.has_enabled_startup(),
        AppFilter::NeedsAttention => app.needs_attention(),
    }
}

fn matches_search_query(app: &AppEntry, q: &str) -> bool {
    contains_ignore_case(&app.name, q)
        || contains_ignore_case(&app.publisher, q)
        || contains_ignore_case(&app.search_keywords, q)
        || contains_ignore_case(&app.kind_label, q)
}

fn compare_apps(a: &AppEntry, b: &AppEntry, sort: AppSortMode) -> Ordering {
    match sort {
        AppSortMode::Size => b.total_mb().cmp(&a.total_mb()),
        AppSortMode::Cache => b.cache_mb.cmp(&a.cache_mb),
        AppSortMode::Name => cmp_ignore_case(&a.name, &b.name),
    }
    .then_with(|| cmp_ignore_case(&a.name, &b.name))
}

#[inline]
fn cmp_ignore_case(a: &str, b: &str) -> Ordering {
    if a.is_ascii() && b.is_ascii() {
        for (ba, bb) in a.bytes().zip(b.bytes()) {
            let ord = ba.to_ascii_lowercase().cmp(&bb.to_ascii_lowercase());
            if ord != Ordering::Equal {
                return ord;
            }
        }
        return a.len().cmp(&b.len());
    }
    a.chars()
        .flat_map(char::to_lowercase)
        .cmp(b.chars().flat_map(char::to_lowercase))
}

#[inline]
fn contains_ignore_case(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if haystack.is_ascii() && needle_lower.is_ascii() {
        let h = haystack.as_bytes();
        let n = needle_lower.as_bytes();
        return h.len() >= n.len()
            && h.windows(n.len())
                .any(|w| w.iter().zip(n).all(|(&a, &b)| a.to_ascii_lowercase() == b));
    }
    if !haystack.chars().any(char::is_uppercase) {
        return haystack.contains(needle_lower);
    }
    haystack.to_lowercase().contains(needle_lower)
}

fn build_initial_wizard(app: &AppEntry, mode: UninstallMode, has_locks: bool) -> UninstallWizardState {
    let app_rem = (app.app_mb / 7).max(12);
    let cache_rem = (app.cache_mb / 2).max(18);
    UninstallWizardState {
        app_id: app.id.clone(),
        mode,
        step: if has_locks { UninstallStep::LockCheck } else { UninstallStep::Uninstalling },
        progress_pct: if has_locks { 0 } else { 42 },
        scan_elapsed_ms: 16,
        show_protected_skipped: false,
        freed_mb: 0,
        items: vec![
            LeftoverItem {
                id: "lo-install".into(), confidence: LeftoverConfidence::High,
                path: app.install_dir.clone(), size_mb: app_rem,
                reason: "原安装目录残留".into(), is_registry: false, checked: true,
            },
            LeftoverItem {
                id: "lo-shortcut".into(), confidence: LeftoverConfidence::High,
                path: format!("桌面快捷方式 ({}.lnk)", app.name), size_mb: 0,
                reason: "已失效的快捷方式".into(), is_registry: false, checked: true,
            },
            LeftoverItem {
                id: "lo-appdata".into(), confidence: LeftoverConfidence::High,
                path: format!(r"AppData\Roaming\{}\{}", app.publisher, app.name), size_mb: cache_rem,
                reason: "该应用的配置与缓存".into(), is_registry: false, checked: true,
            },
            LeftoverItem {
                id: "lo-registry".into(), confidence: LeftoverConfidence::Medium,
                path: "应用卸载与配置注册表项 (3 项)".into(), size_mb: 0,
                reason: "将自动导出 .reg 备份".into(), is_registry: true, checked: false,
            },
            LeftoverItem {
                id: "lo-shared".into(), confidence: LeftoverConfidence::ProtectedShared,
                path: format!(r"AppData\Local\{}", app.publisher), size_mb: 84,
                reason: "同厂商共享目录（存在其他软件，已自动保护跳过）".into(),
                is_registry: false, checked: false,
            },
        ],
    }
}

pub(super) fn build_migration_target_path(drive_letter: &str, folder_slug: &str) -> String {
    let letter = drive_letter
        .trim()
        .trim_end_matches(['\\', '/'])
        .trim_end_matches(':')
        .to_ascii_uppercase();
    let letter = if letter.is_empty() { "D".to_owned() } else { letter };
    format!(r"{letter}:\NanoAppData\{folder_slug}")
}

pub(super) fn default_fallback_volumes() -> Vec<MigrationDriveOption> {
    vec![
        MigrationDriveOption {
            drive_letter: "C".into(),
            root_path: r"C:\".into(),
            label: "Windows".into(),
            free_mb: 128 * 1024,
            total_mb: 512 * 1024,
            is_system_drive: true,
        },
        MigrationDriveOption {
            drive_letter: "D".into(),
            root_path: r"D:\".into(),
            label: "Data".into(),
            free_mb: 342 * 1024,
            total_mb: 1024 * 1024,
            is_system_drive: false,
        },
    ]
}
