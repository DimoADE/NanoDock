//! Unit tests for NanoAppManager projection, scene registration, focus matching, and
//! non-blocking callback routing via [`AppMgrHostBridge`].

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use nano_config::NanoAppManagerPreferences;
use nano_i18n::UiLocale;
use shell_appmgr::{
    AppDataPath, AppDataPathKind, AppHealthFlags, AppKind, AppPrivacyEntry, AppProcessEntry,
    AppRecord, AppStorageBreakdown, FirewallRuleState, LeftoverConfidence, LeftoverItem,
    LeftoverKind, PrivacyAccessState, PrivacyCapability, QuarantineBatch, QuarantineItemRecord,
    StartupEntry, StartupEntryScope, StartupEntrySource,
};

use crate::ui::{
    AppBrandTone, AppFilter, AppMgrAction, AppMgrNav, AppMgrPopupMenu, AppMgrSheet,
    LeftoverConfidence as UiLeftoverConfidence, NanoAppManagerState,
};

use super::actions::handle_appmgr_action;
use super::bridge::{AppMgrFocusRequest, strip_aumid_prefix};
use super::controller::{match_app_id, match_app_record_id};
use super::window::{AppMgrLaunchConfig, build_app_and_controller};
use super::projection::{
    bytes_to_mb, derive_brand_tone, project_inventory_snapshot, project_leftover_items,
    project_preferences, project_quarantine_batches,
};
use super::scenes::{APPMGR_SCENES, apply_initial_appmgr_scene};

#[test]
fn all_required_snap_scenes_are_registered_and_apply_cleanly() {
    let expected = [
        "appmgr-main-light",
        "appmgr-main-dark",
        "appmgr-main-rt",
        "appmgr-perms-light",
        "appmgr-perms-dark",
        "appmgr-perms-rt",
        "appmgr-filter-light",
        "appmgr-filter-dark",
        "appmgr-filter-rt",
        "appmgr-wizard-light",
        "appmgr-wizard-dark",
        "appmgr-wizard-rt",
        "appmgr-migrate-light",
        "appmgr-migrate-dark",
        "appmgr-migrate-rt",
        "appmgr-startup-dark",
        "appmgr-privacy-dark",
        "appmgr-quarantine-dark",
    ];
    assert_eq!(APPMGR_SCENES.len(), expected.len());
    for name in expected {
        assert!(
            APPMGR_SCENES.iter().any(|(n, _)| *n == name),
            "missing required scene `{name}`"
        );
        let mut st = NanoAppManagerState::default();
        apply_initial_appmgr_scene(&mut st, name);
        assert!(!st.apps.is_empty(), "scene `{name}` should populate sample apps");
    }

    // Verify filter dropdown scene opens Filter menu and exposes strictly 5 filters (no Store item).
    let mut filter_st = NanoAppManagerState::default();
    apply_initial_appmgr_scene(&mut filter_st, "appmgr-filter-dark");
    assert_eq!(filter_st.open_menu, Some(AppMgrPopupMenu::Filter));
    assert_eq!(AppFilter::ALL.len(), 5);

    let mut wizard_st = NanoAppManagerState::default();
    apply_initial_appmgr_scene(&mut wizard_st, "appmgr-wizard-light");
    assert!(matches!(wizard_st.sheet, AppMgrSheet::Uninstall(_)));

    let mut migrate_st = NanoAppManagerState::default();
    apply_initial_appmgr_scene(&mut migrate_st, "appmgr-migrate-rt");
    assert!(migrate_st.reduce_transparency);
    assert!(matches!(migrate_st.sheet, AppMgrSheet::Migrate(_)));

    let mut startup_st = NanoAppManagerState::default();
    apply_initial_appmgr_scene(&mut startup_st, "appmgr-startup-dark");
    assert_eq!(startup_st.nav, AppMgrNav::Startup);

    let mut privacy_st = NanoAppManagerState::default();
    apply_initial_appmgr_scene(&mut privacy_st, "appmgr-privacy-dark");
    assert_eq!(privacy_st.nav, AppMgrNav::Privacy);

    let mut quarantine_st = NanoAppManagerState::default();
    apply_initial_appmgr_scene(&mut quarantine_st, "appmgr-quarantine-dark");
    assert_eq!(quarantine_st.nav, AppMgrNav::Quarantine);
}

#[test]
fn projection_maps_inventory_startups_privacy_firewall_processes_and_quarantine() {
    let apps = vec![AppRecord {
        id: "app:wechat".into(),
        name: "WeChat".into(),
        publisher: "Tencent".into(),
        version: "3.9.10".into(),
        kind: AppKind::Win32Registry,
        install_dir: Some(PathBuf::from(r"C:\Program Files\Tencent\WeChat")),
        executable_path: Some(PathBuf::from(r"C:\Program Files\Tencent\WeChat\WeChat.exe")),
        storage: AppStorageBreakdown {
            program_bytes: 512 * 1024 * 1024,
            user_data_bytes: 2 * 1024 * 1024 * 1024,
            cache_bytes: 256 * 1024 * 1024,
        },
        data_paths: vec![AppDataPath {
            label: "Cache".into(),
            path: PathBuf::from(r"C:\Users\Alex\AppData\Roaming\WeChat\Cache"),
            kind: AppDataPathKind::Cache,
            size_bytes: 256 * 1024 * 1024,
            is_junction: false,
            junction_target: None,
        }],
        health: AppHealthFlags::default(),
        ..AppRecord::default()
    }];
    let startups = vec![StartupEntry {
        id: "run:wechat".into(),
        app_id: Some("app:wechat".into()),
        name: "WeChat".into(),
        publisher: "Tencent".into(),
        command: r"C:\Program Files\Tencent\WeChat\WeChat.exe".into(),
        executable_path: Some(PathBuf::from(r"C:\Program Files\Tencent\WeChat\WeChat.exe")),
        source: StartupEntrySource::RegistryRun,
        scope: StartupEntryScope::User,
        enabled: true,
        impact_label: "High".into(),
        backing_location: r"HKCU\Run\WeChat".into(),
        requires_elevation: false,
    }];
    let privacy = vec![AppPrivacyEntry {
        app_id: Some("app:wechat".into()),
        app_name: "WeChat".into(),
        capability: PrivacyCapability::Microphone,
        state: PrivacyAccessState::InUse,
        last_used_unix_secs: Some(1_700_000_000),
        is_live: true,
        can_toggle_directly: false,
        settings_uri: "ms-settings:privacy-microphone".into(),
    }];
    let blocked = vec![FirewallRuleState {
        app_id: "app:wechat".into(),
        executable_path: PathBuf::from(r"C:\Program Files\Tencent\WeChat\WeChat.exe"),
        rule_name: "NanoAppManager Block - WeChat".into(),
        blocked: true,
    }];
    let mut processes = HashMap::new();
    processes.insert(
        "app:wechat".to_owned(),
        vec![AppProcessEntry {
            pid: 4321,
            parent_pid: 100,
            name: "WeChat.exe".into(),
            executable_path: Some(PathBuf::from(r"C:\Program Files\Tencent\WeChat\WeChat.exe")),
            cpu_percent: 3.5,
            memory_bytes: 420 * 1024 * 1024,
            eco_qos: true,
            suspended: false,
            is_protected: false,
        }],
    );

    let icons = HashMap::new();
    let mut run_as_admin = HashMap::new();
    run_as_admin.insert("app:wechat".to_owned(), true);
    let projected = project_inventory_snapshot(
        &apps,
        &startups,
        &privacy,
        &blocked,
        &processes,
        &icons,
        &run_as_admin,
        UiLocale::ZhCn,
    );
    assert_eq!(projected.len(), 1);
    let entry = &projected[0];
    assert_eq!(entry.brand_tone, AppBrandTone::Green);
    assert!(entry.run_as_admin);
    assert_eq!(entry.app_mb, 512);
    assert_eq!(entry.data_mb, 2048);
    assert_eq!(entry.cache_mb, 256);
    assert!(entry.firewall_blocked);
    assert!(entry.is_running());
    assert!(entry.has_enabled_startup());
    assert!(entry.has_live_privacy());
    assert_eq!(match_app_id(&projected, "wechat"), Some("app:wechat".into()));

    let leftovers = project_leftover_items(&[
        LeftoverItem {
            id: "lo-1".into(),
            kind: LeftoverKind::Directory,
            path: r"C:\Apps\Demo".into(),
            size_bytes: 20 * 1024 * 1024,
            confidence: LeftoverConfidence::High,
            reason: "Install dir".into(),
            default_selected: true,
            auto_skipped: false,
        },
        LeftoverItem {
            id: "lo-2".into(),
            kind: LeftoverKind::Directory,
            path: r"C:\Windows\System32".into(),
            size_bytes: 0,
            confidence: LeftoverConfidence::Low,
            reason: "Protected".into(),
            default_selected: false,
            auto_skipped: true,
        },
    ]);
    assert_eq!(leftovers[0].confidence, UiLeftoverConfidence::High);
    assert!(leftovers[0].checked);
    assert_eq!(leftovers[1].confidence, UiLeftoverConfidence::ProtectedShared);
    assert!(!leftovers[1].checked);

    let batches = project_quarantine_batches(
        &[QuarantineBatch {
            id: "q-1".into(),
            app_id: "app:wechat".into(),
            app_name: "WeChat".into(),
            created_unix_secs: 1_700_000_000,
            retention_days: 30,
            total_size_bytes: 64 * 1024 * 1024,
            file_count: 2,
            registry_key_count: 1,
            reg_backup_file: Some("backup.reg".into()),
            items: vec![QuarantineItemRecord {
                id: "item-1".into(),
                kind: LeftoverKind::File,
                original_path: r"C:\Users\Alex\Desktop\WeChat.lnk".into(),
                stored_relative_path: "files/000_WeChat.lnk".into(),
                size_bytes: 4096,
                reason: "Dead shortcut".into(),
            }],
        }],
        UiLocale::EnUs,
    );
    assert_eq!(batches.len(), 1);
    assert_eq!(batches[0].size_mb, 64);
    assert!(batches[0].expanded);
    assert_eq!(bytes_to_mb(0), 0);
    assert_eq!(derive_brand_tone("Visual Studio Code", "Microsoft"), AppBrandTone::Blue);
    let ui_prefs = project_preferences(&NanoAppManagerPreferences::default());
    assert!(ui_prefs.auto_scan_leftovers);
    assert!(ui_prefs.use_quarantine);
}

#[test]
fn headless_controller_routes_actions_without_blocking() {
    let (_app, controller) = build_app_and_controller(
        None,
        AppMgrLaunchConfig {
            dark: true,
            headless: true,
            initial_scene: Some("appmgr-main-dark".into()),
            ..Default::default()
        },
    );
    let weak = Arc::downgrade(&controller);
    let mut state = NanoAppManagerState::default();
    let mut ctrl = controller.lock().expect("lock controller");
    handle_appmgr_action(&mut ctrl, AppMgrAction::RefreshInventory, Some(&mut state), &weak);
    handle_appmgr_action(
        &mut ctrl,
        AppMgrAction::UpdatePreference {
            key: "use_quarantine".into(),
            value: false,
        },
        Some(&mut state),
        &weak,
    );
    assert!(!ctrl.prefs.auto_quarantine_before_delete);
}

#[test]
fn launchpad_uninstall_target_matches_by_aumid_exe_path_install_dir_and_bilingual_title() {
    let records = vec![
        AppRecord {
            id: "win32:wechat".into(),
            name: "WeChat".into(),
            kind: AppKind::Win32Registry,
            install_dir: Some(PathBuf::from(r"C:\Program Files\Tencent\WeChat")),
            executable_path: Some(PathBuf::from(r"C:\Program Files\Tencent\WeChat\WeChat.exe")),
            ..AppRecord::default()
        },
        AppRecord {
            id: "appx:outlook".into(),
            name: "Outlook (new)".into(),
            kind: AppKind::AppxStore,
            package_family_name: Some("Microsoft.OutlookForWindows_8wekyb3d8bbwe".into()),
            ..AppRecord::default()
        },
        AppRecord {
            id: "win32:chrome".into(),
            name: "Google Chrome".into(),
            kind: AppKind::Win32Registry,
            install_dir: Some(PathBuf::from(r"C:\Program Files\Google\Chrome\Application")),
            ..AppRecord::default()
        },
    ];

    // 1. Localized Launchpad shortcut title "微信" matches English registry entry "WeChat" via exe/install_dir.
    assert_eq!(
        match_app_record_id(
            &records,
            &AppMgrFocusRequest {
                title: "微信".into(),
                app_id: Some(r"c:\users\demo\desktop\微信.lnk".into()),
                exe_path: Some(PathBuf::from(r"C:\Program Files\Tencent\WeChat\Weixin.exe")),
                aumid: None,
            }
        ),
        Some("win32:wechat".into())
    );

    // 2. UWP Launchpad item matches by AUMID -> PackageFamilyName even when title differs.
    assert_eq!(
        match_app_record_id(
            &records,
            &AppMgrFocusRequest {
                title: "邮件".into(),
                app_id: Some("uwp:Microsoft.OutlookForWindows_8wekyb3d8bbwe!App".into()),
                exe_path: None,
                aumid: Some("aumid:Microsoft.OutlookForWindows_8wekyb3d8bbwe!App".into()),
            }
        ),
        Some("appx:outlook".into())
    );

    // 3. Install-directory containment matches when exe_path isn't recorded on AppRecord.
    assert_eq!(
        match_app_record_id(
            &records,
            &AppMgrFocusRequest {
                title: "Chrome".into(),
                app_id: None,
                exe_path: Some(PathBuf::from(
                    r"C:\Program Files\Google\Chrome\Application\chrome.exe"
                )),
                aumid: None,
            }
        ),
        Some("win32:chrome".into())
    );

    // 4. strip_aumid_prefix handles non-ASCII inputs cleanly without panicking.
    assert_eq!(strip_aumid_prefix("aumid:Foo!App"), Some("Foo!App"));
    assert_eq!(strip_aumid_prefix(r"shell:AppsFolder\Bar!App"), Some("Bar!App"));
    assert_eq!(strip_aumid_prefix("微信"), Some("微信"));
}

#[test]
fn release_enrichment_clears_heavy_caches_and_resets_loaded_flag() {
    let (_app, controller) = build_app_and_controller(
        None,
        AppMgrLaunchConfig {
            dark: true,
            headless: true,
            ..Default::default()
        },
    );
    let mut ctrl = controller.lock().expect("lock controller");
    ctrl.open = true;
    ctrl.has_loaded_once = true;
    ctrl.cache.apps.push(AppRecord {
        id: "app:demo".into(),
        name: "Demo".into(),
        ..AppRecord::default()
    });
    ctrl.cache.processes.insert(
        "app:demo".into(),
        vec![AppProcessEntry {
            pid: 99,
            parent_pid: 1,
            name: "demo.exe".into(),
            executable_path: None,
            cpu_percent: 1.0,
            memory_bytes: 1024,
            eco_qos: false,
            suspended: false,
            is_protected: false,
        }],
    );
    ctrl.cache.wizard_leftovers.insert(
        "app:demo".into(),
        vec![LeftoverItem {
            id: "lo-1".into(),
            kind: LeftoverKind::Directory,
            path: r"C:\Temp\Demo".into(),
            size_bytes: 4096,
            confidence: LeftoverConfidence::High,
            reason: "Residual".into(),
            default_selected: true,
            auto_skipped: false,
        }],
    );
    ctrl.cache.storage_analyzed.insert("app:demo".into());
    let prev_gen = ctrl.cache.enrich_gen;

    ctrl.on_window_released();

    assert!(!ctrl.open);
    assert!(!ctrl.has_loaded_once);
    assert_ne!(ctrl.cache.enrich_gen, prev_gen);
    assert!(ctrl.cache.apps.is_empty());
    assert!(ctrl.cache.processes.is_empty());
    assert!(ctrl.cache.wizard_leftovers.is_empty());
    assert!(ctrl.cache.storage_analyzed.is_empty());
    assert!(ctrl.cache.icons.is_empty());
    assert!(ctrl.cache.quarantine.is_empty());
}

#[test]
fn headless_app_keeps_controller_alive_after_dropping_returned_arc() {
    let (app, controller) = build_app_and_controller(
        None,
        AppMgrLaunchConfig {
            dark: true,
            headless: true,
            initial_scene: Some("appmgr-main-dark".into()),
            ..Default::default()
        },
    );
    let weak = Arc::downgrade(&controller);
    drop(controller);
    assert!(
        weak.upgrade().is_some(),
        "headless App must retain controller so Weak UI callbacks do not dangle"
    );
    drop(app);
    assert!(
        weak.upgrade().is_none(),
        "dropping headless App must release controller without leaking"
    );
}
