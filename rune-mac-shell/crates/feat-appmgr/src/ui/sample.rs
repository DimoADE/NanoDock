//! Deterministic rich sample states for offline `--snap` visual verification and unit tests
//! across Light, Dark, and Reduce Transparency modes.

use nano_i18n::UiLocale;

use super::model::{
    AppDetailTab, AppFilter, AppMgrNav, AppMgrPopupMenu, AppMgrSheet, AppSortMode,
    LeftoverConfidence, LeftoverItem, MigrateSheetState, MigrationDriveOption, QuarantineBatch,
    QuarantineItem, UninstallMode, UninstallStep, UninstallWizardState,
};
use super::sample_catalog::sample_apps;
use super::state::NanoAppManagerState;

/// Main 3-pane workspace sample (`Apps` nav, WeChat selected on `Overview` tab).
pub fn sample_main_state(dark: bool, reduce_transparency: bool) -> NanoAppManagerState {
    NanoAppManagerState {
        locale: UiLocale::ZhCn,
        dark,
        reduce_transparency,
        nav: AppMgrNav::Apps,
        app_filter: AppFilter::All,
        sort_mode: AppSortMode::Size,
        selected_app_id: "wechat".into(),
        detail_tab: AppDetailTab::Overview,
        apps: sample_apps(),
        quarantine: sample_quarantine_batches(),
        ..Default::default()
    }
}

/// Main workspace with the 5-item Filter dropdown `MacMenu` expanded via `DualPlaneOverlayHost`.
pub fn sample_filter_menu_open_state(dark: bool, reduce_transparency: bool) -> NanoAppManagerState {
    let mut state = sample_main_state(dark, reduce_transparency);
    state.open_menu = Some(AppMgrPopupMenu::Filter);
    state
}

/// Uninstall Wizard modal sheet sample (Step 3 Leftover Review with protected items collapsed).
pub fn sample_uninstall_wizard_state(dark: bool, reduce_transparency: bool) -> NanoAppManagerState {
    let mut state = sample_main_state(dark, reduce_transparency);
    state.selected_app_id = "vscode".into();
    state.sheet = AppMgrSheet::Uninstall(UninstallWizardState {
        app_id: "vscode".into(),
        mode: UninstallMode::Standard,
        step: UninstallStep::LeftoverReview,
        progress_pct: 100,
        scan_elapsed_ms: 16,
        show_protected_skipped: false,
        committing: false,
        freed_mb: 0,
        items: vec![
            LeftoverItem {
                id: "lo-1".into(),
                confidence: LeftoverConfidence::High,
                path: r"C:\Users\Alex\AppData\Local\Programs\Microsoft VS Code".into(),
                size_mb: 58,
                reason: "原安装目录残留".into(),
                is_registry: false,
                checked: true,
            },
            LeftoverItem {
                id: "lo-2".into(),
                confidence: LeftoverConfidence::High,
                path: "桌面快捷方式 (Visual Studio Code.lnk)".into(),
                size_mb: 0,
                reason: "已失效的快捷方式".into(),
                is_registry: false,
                checked: true,
            },
            LeftoverItem {
                id: "lo-3".into(),
                confidence: LeftoverConfidence::High,
                path: r"C:\Users\Alex\AppData\Roaming\Code\Cache".into(),
                size_mb: 112,
                reason: "该应用的配置与缓存".into(),
                is_registry: false,
                checked: true,
            },
            LeftoverItem {
                id: "lo-4".into(),
                confidence: LeftoverConfidence::Medium,
                path: "应用卸载与配置注册表项 (3 项)".into(),
                size_mb: 0,
                reason: "将自动导出 .reg 备份".into(),
                is_registry: true,
                checked: false,
            },
            LeftoverItem {
                id: "lo-5".into(),
                confidence: LeftoverConfidence::ProtectedShared,
                path: r"C:\Users\Alex\AppData\Local\Microsoft".into(),
                size_mb: 84,
                reason: "同厂商共享目录（存在其他软件，已自动保护跳过）".into(),
                is_registry: false,
                checked: false,
            },
        ],
    });
    state
}

/// Data Migration modal sheet sample for WeChat with selectable drives (including system drive `C:`).
pub fn sample_migrate_state(dark: bool, reduce_transparency: bool) -> NanoAppManagerState {
    let mut state = sample_main_state(dark, reduce_transparency);
    state.selected_app_id = "wechat".into();
    let volumes = vec![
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
        MigrationDriveOption {
            drive_letter: "E".into(),
            root_path: r"E:\".into(),
            label: "Games".into(),
            free_mb: 516 * 1024,
            total_mb: 1024 * 1024,
            is_system_drive: false,
        },
    ];
    state.migration_volumes = volumes.clone();
    state.sheet = AppMgrSheet::Migrate(MigrateSheetState {
        app_id: "wechat".into(),
        folder_slug: "微信WeChat".into(),
        volumes,
        selected_drive: "D".into(),
        source_path: r"C:\Users\Alex\Documents\WeChat Files".into(),
        target_path: r"D:\NanoAppData\微信WeChat".into(),
        data_mb: 14_920,
        target_free_label: "剩余 342.0 GB".into(),
        completed_stages: 0,
        running: false,
        done: false,
    });
    state
}

/// Permissions & Processes detail tab sample showing grouped System & App Permissions.
pub fn sample_permissions_tab_state(dark: bool, reduce_transparency: bool) -> NanoAppManagerState {
    let mut state = sample_main_state(dark, reduce_transparency);
    state.selected_app_id = "wechat".into();
    state.detail_tab = AppDetailTab::Permissions;
    state
}

/// Full-width Startup management page sample.
pub fn sample_startup_state(dark: bool, reduce_transparency: bool) -> NanoAppManagerState {
    let mut state = sample_main_state(dark, reduce_transparency);
    state.nav = AppMgrNav::Startup;
    state
}

/// Full-width Privacy & Network Control page sample.
pub fn sample_privacy_state(dark: bool, reduce_transparency: bool) -> NanoAppManagerState {
    let mut state = sample_main_state(dark, reduce_transparency);
    state.nav = AppMgrNav::Privacy;
    state
}

/// Full-width Quarantine Recovery page sample with the first batch expanded.
pub fn sample_quarantine_state(dark: bool, reduce_transparency: bool) -> NanoAppManagerState {
    let mut state = sample_main_state(dark, reduce_transparency);
    state.nav = AppMgrNav::Quarantine;
    state
}

fn sample_quarantine_batches() -> Vec<QuarantineBatch> {
    vec![
        QuarantineBatch {
            id: "q1".into(),
            app_name: "Zoom Workplace".into(),
            time_label: "2 天前".into(),
            days_left: 28,
            size_mb: 186,
            file_count: 6,
            registry_count: 4,
            expanded: true,
            items: vec![
                QuarantineItem {
                    path: r"C:\Users\Alex\AppData\Roaming\Zoom".into(),
                    size_mb: 142,
                    reason: "原应用用户配置".into(),
                    is_registry: false,
                },
                QuarantineItem {
                    path: r"C:\Users\Alex\AppData\Local\Zoom".into(),
                    size_mb: 44,
                    reason: "原安装目录残留".into(),
                    is_registry: false,
                },
                QuarantineItem {
                    path: "注册表备份 (zoom_backup.reg)".into(),
                    size_mb: 0,
                    reason: "4 项关联注册表键".into(),
                    is_registry: true,
                },
            ],
        },
        QuarantineBatch {
            id: "q2".into(),
            app_name: "Notion Desktop".into(),
            time_label: "8 天前".into(),
            days_left: 22,
            size_mb: 612,
            file_count: 9,
            registry_count: 2,
            expanded: false,
            items: vec![
                QuarantineItem {
                    path: r"C:\Users\Alex\AppData\Roaming\Notion".into(),
                    size_mb: 590,
                    reason: "原应用缓存与配置".into(),
                    is_registry: false,
                },
                QuarantineItem {
                    path: "桌面失效快捷方式 (Notion.lnk)".into(),
                    size_mb: 0,
                    reason: "指向已删除的程序".into(),
                    is_registry: false,
                },
            ],
        },
    ]
}
