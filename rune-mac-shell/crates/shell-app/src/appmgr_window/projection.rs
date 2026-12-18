//! Pure data projection from `shell_appmgr` domain models into `shell_ui::app_manager` view types.

use std::collections::HashMap;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rune::Pixels;
use shell_appmgr::{
    AppDataPath as EngineDataPath, AppDataPathKind, AppId, AppKind, AppPrivacyEntry,
    AppProcessEntry as EngineProcessEntry, AppRecord, FirewallRuleState,
    LeftoverConfidence as EngineLeftoverConfidence, LeftoverItem as EngineLeftoverItem,
    LeftoverKind, MigrationVolume, PrivacyAccessState, PrivacyCapability,
    QuarantineBatch as EngineQuarantineBatch, StartupEntry as EngineStartupEntry,
    StartupEntrySource, UninstallMode as EngineUninstallMode,
};
use shell_ui::UiLocale;
use shell_ui::app_manager::{
    AppBrandTone, AppDataPath, AppEntry, AppMgrPreferences, AppPermissionRecord, AppProcessEntry,
    AppSortMode, DataPathKind, LeftoverConfidence, LeftoverItem, MigrationDriveOption,
    PermissionKind, QuarantineBatch, QuarantineItem, StartupEntry, StartupImpact, StartupSource,
    UninstallMode, app_mgr_strings,
};
use shell_win32::NanoAppManagerPreferences;

const BYTES_PER_MB: u64 = 1024 * 1024;
const SECS_PER_DAY: u64 = 86_400;

/// Converts bytes into whole megabytes (rounding up non-zero sizes below 1 MB to 1 MB when > 512 KB).
#[inline]
pub(super) fn bytes_to_mb(bytes: u64) -> u64 {
    if bytes == 0 {
        return 0;
    }
    bytes.saturating_add(BYTES_PER_MB / 2) / BYTES_PER_MB
}

/// Derives a crisp macOS-style brand accent tone from an application's name & publisher.
pub(super) fn derive_brand_tone(name: &str, publisher: &str) -> AppBrandTone {
    const HINTS: &[(&[&str], AppBrandTone)] = &[
        (&["wechat", "微信", "spotify", "nvidia"], AppBrandTone::Green),
        (&["visual studio", "vscode", "edge", "telegram", "zoom"], AppBrandTone::Blue),
        (&["discord", "steam", "obsidian", "figma"], AppBrandTone::Indigo),
        (&["adobe", "chrome", "opera", "youtube"], AppBrandTone::Red),
        (&["firefox", "blender", "vlc", "postman"], AppBrandTone::Orange),
        (&["python", "node", "jetbrains", "notion"], AppBrandTone::Amber),
        (&["twitch", "premiere", "after effects", "slack"], AppBrandTone::Purple),
    ];
    let lower = format!("{name} {publisher}").to_ascii_lowercase();
    for &(keywords, tone) in HINTS {
        if keywords.iter().any(|kw| lower.contains(kw)) {
            return tone;
        }
    }
    const PALETTE: [AppBrandTone; 9] = [
        AppBrandTone::Blue, AppBrandTone::Green, AppBrandTone::Indigo,
        AppBrandTone::Red, AppBrandTone::Yellow, AppBrandTone::Purple,
        AppBrandTone::Slate, AppBrandTone::Orange, AppBrandTone::Amber,
    ];
    let hash = name.as_bytes().iter().fold(2_166_136_261u32, |acc, &b| {
        (acc ^ u32::from(b)).wrapping_mul(16_777_619)
    });
    PALETTE[(hash as usize) % PALETTE.len()]
}

/// Maps persisted `NanoAppManagerPreferences` into the pure-UI `AppMgrPreferences` view model.
pub(super) fn project_preferences(prefs: &NanoAppManagerPreferences) -> AppMgrPreferences {
    let root = Path::new(&prefs.default_migration_root);
    let volume_ready = root
        .ancestors()
        .last()
        .is_some_and(Path::exists);
    AppMgrPreferences {
        include_store_apps: true,
        include_game_platforms: true,
        auto_scan_leftovers: prefs.scan_leftovers_after_uninstall,
        use_quarantine: prefs.auto_quarantine_before_delete,
        fast_index_scan: true,
        migration_root: prefs.default_migration_root.clone(),
        target_volume_ready: volume_ready,
    }
}

/// Maps `NanoAppManagerPreferences::default_sort` into the UI [`AppSortMode`].
#[inline]
pub(super) const fn pref_sort_to_ui(default_sort: u32) -> AppSortMode {
    match default_sort {
        1 => AppSortMode::Cache,
        2 => AppSortMode::Name,
        _ => AppSortMode::Size,
    }
}

/// Maps UI [`UninstallMode`] to `shell_appmgr::UninstallMode`.
#[inline]
pub(super) const fn ui_uninstall_mode_to_engine(mode: UninstallMode) -> EngineUninstallMode {
    match mode {
        UninstallMode::Standard => EngineUninstallMode::Standard,
        UninstallMode::ForceClean => EngineUninstallMode::Force,
    }
}

/// Maps UI [`PermissionKind`] to `shell_appmgr::PrivacyCapability`.
#[inline]
pub(super) const fn ui_permission_to_engine(kind: PermissionKind) -> PrivacyCapability {
    match kind {
        PermissionKind::Location => PrivacyCapability::Location,
        PermissionKind::Camera => PrivacyCapability::Webcam,
        PermissionKind::Microphone => PrivacyCapability::Microphone,
        PermissionKind::VoiceActivation => PrivacyCapability::VoiceActivation,
        PermissionKind::Notifications => PrivacyCapability::Notifications,
        PermissionKind::AccountInfo => PrivacyCapability::AccountInfo,
        PermissionKind::Contacts => PrivacyCapability::Contacts,
        PermissionKind::Calendar => PrivacyCapability::Calendar,
        PermissionKind::PhoneCalls => PrivacyCapability::PhoneCalls,
        PermissionKind::CallHistory => PrivacyCapability::CallHistory,
        PermissionKind::Email => PrivacyCapability::Email,
        PermissionKind::Tasks => PrivacyCapability::Tasks,
        PermissionKind::Messaging => PrivacyCapability::Messaging,
        PermissionKind::Radios => PrivacyCapability::Radios,
        PermissionKind::OtherDevices => PrivacyCapability::OtherDevices,
        PermissionKind::AppDiagnostics => PrivacyCapability::AppDiagnostics,
        PermissionKind::AutomaticFileDownloads => PrivacyCapability::AutomaticFileDownloads,
        PermissionKind::Documents => PrivacyCapability::Documents,
        PermissionKind::DownloadsFolder => PrivacyCapability::DownloadsFolder,
        PermissionKind::MusicLibrary => PrivacyCapability::MusicLibrary,
        PermissionKind::Pictures => PrivacyCapability::Pictures,
        PermissionKind::Videos => PrivacyCapability::Videos,
        PermissionKind::FileSystem => PrivacyCapability::FileSystem,
        PermissionKind::ScreenshotBorders => PrivacyCapability::ScreenshotBorders,
        PermissionKind::ScreenCapture => PrivacyCapability::ScreenCapture,
        PermissionKind::TextImageGeneration => PrivacyCapability::TextImageGeneration,
        PermissionKind::Passkeys => PrivacyCapability::Passkeys,
        PermissionKind::Background => PrivacyCapability::BackgroundApps,
    }
}

/// Maps `shell_appmgr::PrivacyCapability` to UI [`PermissionKind`].
#[inline]
pub(super) const fn engine_permission_to_ui(cap: PrivacyCapability) -> Option<PermissionKind> {
    Some(match cap {
        PrivacyCapability::Location => PermissionKind::Location,
        PrivacyCapability::Webcam => PermissionKind::Camera,
        PrivacyCapability::Microphone => PermissionKind::Microphone,
        PrivacyCapability::VoiceActivation => PermissionKind::VoiceActivation,
        PrivacyCapability::Notifications => PermissionKind::Notifications,
        PrivacyCapability::AccountInfo => PermissionKind::AccountInfo,
        PrivacyCapability::Contacts => PermissionKind::Contacts,
        PrivacyCapability::Calendar => PermissionKind::Calendar,
        PrivacyCapability::PhoneCalls => PermissionKind::PhoneCalls,
        PrivacyCapability::CallHistory => PermissionKind::CallHistory,
        PrivacyCapability::Email => PermissionKind::Email,
        PrivacyCapability::Tasks => PermissionKind::Tasks,
        PrivacyCapability::Messaging => PermissionKind::Messaging,
        PrivacyCapability::Radios => PermissionKind::Radios,
        PrivacyCapability::OtherDevices => PermissionKind::OtherDevices,
        PrivacyCapability::AppDiagnostics => PermissionKind::AppDiagnostics,
        PrivacyCapability::AutomaticFileDownloads => PermissionKind::AutomaticFileDownloads,
        PrivacyCapability::Documents => PermissionKind::Documents,
        PrivacyCapability::DownloadsFolder => PermissionKind::DownloadsFolder,
        PrivacyCapability::MusicLibrary => PermissionKind::MusicLibrary,
        PrivacyCapability::Pictures => PermissionKind::Pictures,
        PrivacyCapability::Videos => PermissionKind::Videos,
        PrivacyCapability::FileSystem => PermissionKind::FileSystem,
        PrivacyCapability::ScreenshotBorders => PermissionKind::ScreenshotBorders,
        PrivacyCapability::ScreenCapture => PermissionKind::ScreenCapture,
        PrivacyCapability::TextImageGeneration => PermissionKind::TextImageGeneration,
        PrivacyCapability::Passkeys => PermissionKind::Passkeys,
        PrivacyCapability::BackgroundApps => PermissionKind::Background,
    })
}

/// Projects enumerated fixed NTFS drives into UI [`MigrationDriveOption`] chips.
pub(super) fn project_migration_volumes(volumes: &[MigrationVolume]) -> Vec<MigrationDriveOption> {
    volumes
        .iter()
        .map(|v| MigrationDriveOption {
            drive_letter: v.drive_letter.clone(),
            root_path: v.root_path.clone(),
            label: v.label.clone(),
            free_mb: bytes_to_mb(v.free_bytes),
            total_mb: bytes_to_mb(v.total_bytes),
            is_system_drive: v.is_system_drive,
        })
        .collect()
}

/// Projects full engine inventory + startup + privacy + firewall + live processes into UI `AppEntry` rows.
#[allow(clippy::too_many_arguments)]
pub(super) fn project_inventory_snapshot(
    apps: &[AppRecord],
    startups: &[EngineStartupEntry],
    privacy: &[AppPrivacyEntry],
    blocked: &[FirewallRuleState],
    processes: &HashMap<AppId, Vec<EngineProcessEntry>>,
    icons: &HashMap<AppId, Pixels>,
    run_as_admin: &HashMap<AppId, bool>,
    locale: UiLocale,
) -> Vec<AppEntry> {
    let mut startups_by_app: HashMap<&str, Vec<&EngineStartupEntry>> = HashMap::new();
    for s in startups {
        if let Some(ref app_id) = s.app_id {
            startups_by_app.entry(app_id.as_str()).or_default().push(s);
        }
    }

    let mut privacy_by_app: HashMap<&str, Vec<&AppPrivacyEntry>> = HashMap::new();
    for p in privacy {
        if let Some(ref app_id) = p.app_id {
            privacy_by_app.entry(app_id.as_str()).or_default().push(p);
        }
    }

    let now_secs = current_unix_secs();

    apps.iter()
        .map(|app| {
            let is_blocked = app.health.firewall_blocked
                || blocked.iter().any(|rule| {
                    rule.blocked
                        && (rule.app_id == app.id
                            || app.executable_path.as_ref().is_some_and(|exe| {
                                exe.to_string_lossy()
                                    .eq_ignore_ascii_case(&rule.executable_path.to_string_lossy())
                            }))
                });
            let startup_items = startups_by_app
                .get(app.id.as_str())
                .map(|list| list.iter().map(|s| project_startup_entry(s)).collect())
                .unwrap_or_default();
            let permissions = privacy_by_app
                .get(app.id.as_str())
                .map(|list| {
                    list.iter()
                        .filter_map(|p| project_privacy_entry(p, now_secs, locale))
                        .collect()
                })
                .unwrap_or_default();
            let proc_entries = processes
                .get(&app.id)
                .map(|list| list.iter().map(project_process_entry).collect())
                .unwrap_or_default();
            let data_paths = app.data_paths.iter().map(project_data_path).collect();
            let (kind_label, installer_label) = app_kind_labels(app.kind, locale);
            let install_dir = app
                .install_dir
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            let executable = app
                .executable_path
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            let keywords = build_search_keywords(app);

            AppEntry {
                id: app.id.clone(),
                name: app.name.clone(),
                search_keywords: keywords,
                publisher: if app.publisher.trim().is_empty() {
                    unknown_publisher_label(locale).to_owned()
                } else {
                    app.publisher.clone()
                },
                version: if app.version.trim().is_empty() {
                    "—".to_owned()
                } else {
                    app.version.clone()
                },
                kind_label: kind_label.to_owned(),
                installer_label: installer_label.to_owned(),
                install_dir,
                executable,
                brand_tone: derive_brand_tone(&app.name, &app.publisher),
                icon_pixels: icons.get(&app.id).cloned(),
                is_packaged: app.kind == AppKind::AppxStore,
                run_as_admin: run_as_admin.get(&app.id).copied().unwrap_or(false),
                app_mb: bytes_to_mb(app.storage.program_bytes),
                data_mb: bytes_to_mb(app.storage.user_data_bytes),
                cache_mb: bytes_to_mb(app.storage.cache_bytes),
                migrated_to: app
                    .migrated_to
                    .as_ref()
                    .map(|p| p.to_string_lossy().into_owned()),
                firewall_blocked: is_blocked,
                broken: app.kind == AppKind::Broken || app.health.broken_install,
                data_paths,
                permissions,
                startup_items,
                processes: proc_entries,
            }
        })
        .collect()
}

/// Projects engine quarantine batches into UI [`QuarantineBatch`] cards.
pub(super) fn project_quarantine_batches(
    batches: &[EngineQuarantineBatch],
    locale: UiLocale,
) -> Vec<QuarantineBatch> {
    let now = current_unix_secs();
    batches
        .iter()
        .enumerate()
        .map(|(idx, b)| {
            let elapsed_secs = now.saturating_sub(b.created_unix_secs);
            let elapsed_days = (elapsed_secs / SECS_PER_DAY) as u32;
            let days_left = b.retention_days.saturating_sub(elapsed_days);
            QuarantineBatch {
                id: b.id.clone(),
                app_name: b.app_name.clone(),
                time_label: format_relative_time(elapsed_secs, locale),
                days_left,
                size_mb: bytes_to_mb(b.total_size_bytes),
                file_count: b.file_count,
                registry_count: b.registry_key_count,
                expanded: idx == 0,
                items: b
                    .items
                    .iter()
                    .map(|it| QuarantineItem {
                        path: it.original_path.clone(),
                        size_mb: bytes_to_mb(it.size_bytes),
                        reason: it.reason.clone(),
                        is_registry: it.kind == LeftoverKind::RegistryKey,
                    })
                    .collect(),
            }
        })
        .collect()
}

/// Projects two-stage engine [`EngineLeftoverItem`] records into UI [`LeftoverItem`] rows.
pub(super) fn project_leftover_items(items: &[EngineLeftoverItem]) -> Vec<LeftoverItem> {
    items
        .iter()
        .map(|it| {
            let confidence = if it.auto_skipped || it.confidence == EngineLeftoverConfidence::Low {
                LeftoverConfidence::ProtectedShared
            } else if it.confidence == EngineLeftoverConfidence::High {
                LeftoverConfidence::High
            } else {
                LeftoverConfidence::Medium
            };
            LeftoverItem {
                id: it.id.clone(),
                confidence,
                path: it.path.clone(),
                size_mb: bytes_to_mb(it.size_bytes),
                reason: it.reason.clone(),
                is_registry: it.kind == LeftoverKind::RegistryKey,
                checked: it.default_selected && !it.auto_skipped,
            }
        })
        .collect()
}

pub(super) fn project_data_path(dp: &EngineDataPath) -> AppDataPath {
    let kind = match dp.kind {
        AppDataPathKind::InstallDir => DataPathKind::App,
        AppDataPathKind::Cache | AppDataPathKind::Logs => DataPathKind::Cache,
        AppDataPathKind::UserData | AppDataPathKind::Migrated => DataPathKind::Data,
    };
    AppDataPath {
        label: dp.label.clone(),
        path: dp.path.to_string_lossy().into_owned(),
        size_mb: bytes_to_mb(dp.size_bytes),
        kind,
        migrated: dp.is_junction || dp.kind == AppDataPathKind::Migrated,
    }
}

fn project_startup_entry(entry: &EngineStartupEntry) -> StartupEntry {
    let source = match entry.source {
        StartupEntrySource::RegistryRun => StartupSource::LoginItem,
        StartupEntrySource::StartupFolder => StartupSource::StartupFolder,
        StartupEntrySource::ScheduledTask => StartupSource::ScheduledTask,
        StartupEntrySource::WindowsService => StartupSource::BackgroundService,
    };
    let lower_imp = entry.impact_label.to_ascii_lowercase();
    let impact = if lower_imp.contains("high") || lower_imp.contains("高") {
        StartupImpact::High
    } else if lower_imp.contains("low") || lower_imp.contains("低") {
        StartupImpact::Low
    } else {
        StartupImpact::Medium
    };
    let stealth = matches!(
        entry.source,
        StartupEntrySource::ScheduledTask | StartupEntrySource::WindowsService
    );
    StartupEntry {
        id: entry.id.clone(),
        name: entry.name.clone(),
        source,
        command_path: entry.command.clone(),
        impact,
        enabled: entry.enabled,
        stealth,
    }
}

fn project_privacy_entry(
    entry: &AppPrivacyEntry,
    now_secs: u64,
    locale: UiLocale,
) -> Option<AppPermissionRecord> {
    let kind = engine_permission_to_ui(entry.capability)?;
    let status_label = privacy_status_label(entry.state, locale).to_owned();
    let last_used = entry
        .last_used_unix_secs
        .map(|ts| format_relative_time(now_secs.saturating_sub(ts), locale))
        .unwrap_or_else(|| "—".to_owned());
    Some(AppPermissionRecord {
        kind,
        label: permission_label(kind, locale).to_owned(),
        status_label,
        last_used,
        live: entry.is_live,
        toggleable: entry.can_toggle_directly,
        allowed: matches!(entry.state, PrivacyAccessState::Allowed | PrivacyAccessState::InUse),
    })
}

fn privacy_status_label(state: PrivacyAccessState, locale: UiLocale) -> &'static str {
    let (en, tw, cn) = match state {
        PrivacyAccessState::InUse => ("In Use", "使用中", "使用中"),
        PrivacyAccessState::Allowed => ("Allowed", "已允許", "已允许"),
        PrivacyAccessState::Denied => ("Denied", "已拒絕", "已拒绝"),
        PrivacyAccessState::Unknown => ("System Managed", "系統管理", "系统管理"),
    };
    pick_locale_str(locale, cn, tw, en)
}

fn project_process_entry(proc_entry: &EngineProcessEntry) -> AppProcessEntry {
    AppProcessEntry {
        pid: proc_entry.pid,
        name: proc_entry.name.clone(),
        cpu_pct: proc_entry.cpu_percent,
        mem_mb: bytes_to_mb(proc_entry.memory_bytes),
        eco_mode: proc_entry.eco_qos,
        frozen: proc_entry.suspended,
    }
}

fn app_kind_labels(kind: AppKind, locale: UiLocale) -> (&'static str, &'static str) {
    let en = matches!(locale, UiLocale::EnUs);
    match kind {
        AppKind::Win32Registry => (if en { "Desktop App" } else { "桌面应用" }, "Win32 Installer"),
        AppKind::Msi => (if en { "Windows Installer" } else { "MSI 安装包" }, "MSI Package"),
        AppKind::AppxStore => (if en { "Store / MSIX" } else { "商店应用 (MSIX)" }, "AppX / MSIX"),
        AppKind::Portable => (
            if en { "Portable App" } else { "绿色便携应用" },
            if en { "Portable" } else { "免安装" },
        ),
        AppKind::Broken => (
            if en { "Broken Entry" } else { "失效残留项" },
            if en { "Missing Files" } else { "安装目录已缺失" },
        ),
    }
}

fn permission_label(kind: PermissionKind, locale: UiLocale) -> &'static str {
    app_mgr_strings(locale).permission_label(kind)
}

fn unknown_publisher_label(locale: UiLocale) -> &'static str {
    pick_locale_str(locale, "未知发布商", "未知發行商", "Unknown Publisher")
}

#[inline]
const fn pick_locale_str(locale: UiLocale, cn: &'static str, tw: &'static str, en: &'static str) -> &'static str {
    match locale {
        UiLocale::EnUs => en,
        UiLocale::ZhTw | UiLocale::ZhHk => tw,
        UiLocale::ZhCn => cn,
    }
}

fn build_search_keywords(app: &AppRecord) -> String {
    let mut parts = Vec::new();
    if let Some(ref pfn) = app.package_family_name {
        parts.push(pfn.as_str());
    }
    if let Some(exe) = app.executable_path.as_deref().and_then(|p| p.file_stem()).and_then(|s| s.to_str()) {
        parts.push(exe);
    }
    parts.join(" ")
}

fn format_relative_time(elapsed_secs: u64, locale: UiLocale) -> String {
    if elapsed_secs < 120 {
        return pick_locale_str(locale, "刚刚", "剛剛", "Just now").to_owned();
    }
    if elapsed_secs < 3600 {
        let m = elapsed_secs / 60;
        return format!("{m}{}", pick_locale_str(locale, " 分钟前", " 分鐘前", "m ago"));
    }
    if elapsed_secs < SECS_PER_DAY {
        let h = elapsed_secs / 3600;
        return format!("{h}{}", pick_locale_str(locale, " 小时前", " 小時前", "h ago"));
    }
    let d = elapsed_secs / SECS_PER_DAY;
    format!("{d}{}", pick_locale_str(locale, " 天前", " 天前", "d ago"))
}

fn current_unix_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}
