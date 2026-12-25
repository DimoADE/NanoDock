//! Unit tests for NanoAppManager pure declarative UI, filtering/sorting, wizard state transitions,
//! localization hygiene (including 4-locale `build_initial_wizard`), and multi-mode headless
//! runtime layout across all 7 sample states.

use std::sync::{Arc, Mutex};

use nano_i18n::UiLocale;
use rune::{Env, Key, Mods, Runtime, TextEdit};

use super::i18n::app_mgr_strings;
use super::model::{
    AppDetailTab, AppFilter, AppMgrAction, AppMgrNav, AppMgrPopupMenu, AppMgrSheet, AppSortMode,
    LeftoverConfidence, NANOAPPMGR_DEFAULT_SIZE, NANOAPPMGR_MIN_SIZE, UninstallMode, UninstallStep,
    format_mb,
};
use super::sample::{
    sample_filter_menu_open_state, sample_main_state, sample_migrate_state, sample_privacy_state,
    sample_quarantine_state, sample_startup_state, sample_uninstall_wizard_state,
};
use super::state::{build_initial_wizard, handle_app_manager_key_shortcut};
use super::view::app_manager_view;

#[test]
fn window_size_constants_match_spec() {
    assert_eq!(NANOAPPMGR_DEFAULT_SIZE, (1120.0, 720.0));
    assert_eq!(NANOAPPMGR_MIN_SIZE, (860.0, 560.0));
}

#[test]
fn filter_menu_has_exactly_five_items_and_no_store_filter() {
    assert_eq!(AppFilter::ALL.len(), 5);
    assert_eq!(
        AppFilter::ALL,
        [
            AppFilter::All,
            AppFilter::Running,
            AppFilter::Large,
            AppFilter::Startup,
            AppFilter::NeedsAttention,
        ]
    );
    for locale in UiLocale::ALL {
        let s = app_mgr_strings(*locale);
        for f in AppFilter::ALL {
            let lbl = s.filter_label(f);
            assert!(!lbl.contains("商店"), "unexpected store filter in {locale:?}: {lbl}");
            assert!(
                !lbl.to_ascii_lowercase().contains("store"),
                "unexpected store filter in {locale:?}: {lbl}"
            );
            assert!(!lbl.contains('○'), "forbidden radio circle in filter label: {lbl}");
        }
    }
}

#[test]
fn detail_tabs_are_streamlined_to_three() {
    assert_eq!(AppDetailTab::ALL.len(), 3);
    for (idx, tab) in AppDetailTab::ALL.into_iter().enumerate() {
        assert_eq!(tab.index(), idx);
        assert_eq!(AppDetailTab::from_index(idx), tab);
    }
}

#[test]
fn filtering_and_sorting_work_accurately() {
    let mut state = sample_main_state(false, false);
    assert_eq!(state.filter_count(AppFilter::All), 9);
    assert_eq!(state.filter_count(AppFilter::Running), 5);
    assert_eq!(state.filter_count(AppFilter::Large), 5);
    assert_eq!(state.filter_count(AppFilter::Startup), 4);
    assert_eq!(state.filter_count(AppFilter::NeedsAttention), 4);

    let by_size = state.filtered_apps();
    assert_eq!(by_size[0].id, "cyberpunk");
    assert_eq!(by_size[1].id, "wechat");

    state.sort_mode = AppSortMode::Cache;
    let by_cache = state.filtered_apps();
    assert_eq!(by_cache[0].id, "wechat");
    assert_eq!(by_cache[1].id, "discord");

    state.app_filter = AppFilter::NeedsAttention;
    state.search = TextEdit::new("adobe");
    let filtered = state.filtered_apps();
    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered[0].id, "acrobat");
}

#[test]
fn wizard_protected_items_collapsed_by_default_and_quarantine_commit_works() {
    let mut state = sample_main_state(false, false);
    let captured: Arc<Mutex<Vec<AppMgrAction>>> = Arc::new(Mutex::new(Vec::new()));
    let cap_clone = Arc::clone(&captured);
    state.on_action = Some(Arc::new(move |act| cap_clone.lock().unwrap().push(act)));

    let initial_q_len = state.quarantine.len();
    state.open_uninstall_wizard("vscode", UninstallMode::Standard);
    let AppMgrSheet::Uninstall(ref wiz) = state.sheet else {
        panic!("expected Uninstall sheet");
    };
    assert_eq!(wiz.step, UninstallStep::LockCheck);
    assert!(!wiz.show_protected_skipped);
    assert_eq!(wiz.protected_count(), 1);
    for item in &wiz.items {
        match item.confidence {
            LeftoverConfidence::High => assert!(item.checked),
            LeftoverConfidence::Medium | LeftoverConfidence::ProtectedShared => assert!(!item.checked),
        }
    }

    state.commit_wizard_quarantine();
    // P1-02: UI must NOT fabricate quarantine batches or mark Complete before the backend succeeds.
    assert_eq!(state.quarantine.len(), initial_q_len);
    let AppMgrSheet::Uninstall(ref wiz_after) = state.sheet else {
        panic!("expected Uninstall sheet remaining in progress");
    };
    assert_eq!(wiz_after.step, UninstallStep::LockCheck);
    assert!(wiz_after.committing);

    let actions = captured.lock().unwrap();
    assert!(actions.iter().any(|a| matches!(
        a,
        AppMgrAction::WizardCommitQuarantine { app_id, .. } if app_id == "vscode"
    )));
}

#[test]
fn build_initial_wizard_localizes_all_four_locales_without_simplified_leakage() {
    let sample = sample_main_state(false, false);
    let vscode = sample
        .apps
        .iter()
        .find(|a| a.id == "vscode")
        .expect("vscode sample entry");

    // 1. EnUs must contain zero CJK characters across all wizard leftover paths and reasons.
    let en_wiz = build_initial_wizard(vscode, UninstallMode::Standard, false, UiLocale::EnUs);
    assert_eq!(en_wiz.items.len(), 5);
    for item in &en_wiz.items {
        let has_cjk = |text: &str| {
            text.chars()
                .any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c) || ('\u{3400}'..='\u{4DBF}').contains(&c))
        };
        assert!(
            !has_cjk(&item.path),
            "EnUs wizard path leaked CJK characters: {}",
            item.path
        );
        assert!(
            !has_cjk(&item.reason),
            "EnUs wizard reason leaked CJK characters: {}",
            item.reason
        );
    }

    // 2. ZhTw & ZhHk must emit Traditional Chinese labels with zero Simplified-only tokens.
    let simplified_only = ["安装", "目录", "残留", "快捷方式", "缓存", "注册表", "导出", "软件", "跳过"];
    for locale in [UiLocale::ZhTw, UiLocale::ZhHk] {
        let wiz = build_initial_wizard(vscode, UninstallMode::Standard, false, locale);
        let combined: String = wiz
            .items
            .iter()
            .map(|it| format!("{} | {}", it.path, it.reason))
            .collect::<Vec<_>>()
            .join("\n");
        for bad in simplified_only {
            assert!(
                !combined.contains(bad),
                "{locale:?} wizard leaked Simplified token `{bad}` in:\n{combined}"
            );
        }
        assert!(combined.contains("安裝目錄殘留"));
        assert!(combined.contains("桌面捷徑"));
        assert!(combined.contains("登錄項目"));
        assert!(combined.contains("共用目錄"));
    }

    // 3. ZhCn emits Simplified Chinese labels.
    let cn_wiz = build_initial_wizard(vscode, UninstallMode::Standard, false, UiLocale::ZhCn);
    assert_eq!(cn_wiz.items[0].reason, "原安装目录残留");
    assert!(cn_wiz.items[1].path.starts_with("桌面快捷方式"));
    assert_eq!(cn_wiz.items[3].reason, "将自动导出 .reg 备份");
}

#[test]
fn p1_02_open_migrate_sheet_does_not_fabricate_volumes_when_empty() {
    let mut state = sample_main_state(false, false);
    state.migration_volumes.clear();
    state.open_migrate_sheet("wechat");
    let AppMgrSheet::Migrate(ref mig) = state.sheet else {
        panic!("expected Migrate sheet");
    };
    assert!(mig.volumes.is_empty(), "must not fabricate fake C:/D: volumes");
    assert!(mig.selected_drive.is_empty());
    assert!(mig.target_path.is_empty());
    assert!(!mig.running && !mig.done && mig.completed_stages == 0);
}

#[test]
fn escape_shortcut_dismisses_menus_then_sheet_then_search() {
    let mut state = sample_filter_menu_open_state(false, false);
    state.sheet = sample_migrate_state(false, false).sheet;
    state.search = TextEdit::new("wechat");

    assert!(handle_app_manager_key_shortcut(&mut state, &Key::Escape, Mods::default()));
    assert_eq!(state.open_menu, None);
    assert_ne!(state.sheet, AppMgrSheet::None);

    assert!(handle_app_manager_key_shortcut(&mut state, &Key::Escape, Mods::default()));
    assert_eq!(state.sheet, AppMgrSheet::None);
    assert_eq!(state.search.text, "wechat");

    assert!(handle_app_manager_key_shortcut(&mut state, &Key::Escape, Mods::default()));
    assert!(state.search.text.is_empty());
}

#[test]
fn user_visible_copy_contains_no_banned_internal_jargon() {
    let banned = [
        "ConsentStore",
        "StartupApproved",
        "Job Object",
        "NTFS Junction",
        "Gate 13",
        "DIP",
        "px",
        "::",
        "○",
    ];
    for locale in UiLocale::ALL {
        let s = app_mgr_strings(*locale);
        let debug_dump = format!("{s:?}");
        for term in banned {
            assert!(
                !debug_dump.contains(term),
                "forbidden internal term `{term}` leaked into {locale:?} copy"
            );
        }
    }
}

#[test]
fn format_mb_formats_megabytes_and_gigabytes_cleanly() {
    assert_eq!(format_mb(0), "0 MB");
    assert_eq!(format_mb(385), "385 MB");
    assert_eq!(format_mb(1536), "1.50 GB");
    assert_eq!(format_mb(14_920), "14.6 GB");
}

#[test]
fn all_seven_sample_views_render_cleanly_in_light_dark_and_reduce_transparency() {
    let modes = [(false, false), (true, false), (false, true), (true, true)];
    for (dark, rt_mode) in modes {
        let mut main_rt = Runtime::new(
            sample_main_state(dark, rt_mode),
            app_manager_view,
            NANOAPPMGR_DEFAULT_SIZE,
            Env::new(dark, 1.0),
        );
        main_rt.frame(0.0);
        assert!(main_rt.find("appmgr-nav-apps").is_some());
        assert!(main_rt.find("appmgr-nav-startup").is_some());
        assert!(main_rt.find("appmgr-nav-privacy").is_some());
        assert!(main_rt.find("appmgr-nav-quarantine").is_some());
        assert!(main_rt.find("appmgr-nav-settings").is_some());
        assert!(main_rt.find("appmgr-list-pane").is_some());
        assert!(main_rt.find("appmgr-detail-pane").is_some());
        assert!(main_rt.find("appmgr-filter-trigger").is_some());

        // Exercise Storage, Permissions, Sort menu, Batch bar, and Settings page.
        main_rt.update(|s, _| {
            s.detail_tab = AppDetailTab::Storage;
            s.open_menu = Some(AppMgrPopupMenu::Sort);
            s.batch_mode = true;
            s.batch_selected_ids = vec!["wechat".into()];
        });
        main_rt.frame(0.0);
        assert!(main_rt.find("appmgr-batch-bar").is_some());

        main_rt.update(|s, _| {
            s.open_menu = None;
            s.detail_tab = AppDetailTab::Permissions;
        });
        main_rt.frame(0.0);
        assert!(main_rt.find("appmgr-tab-advanced-wechat").is_some());

        main_rt.update(|s, _| s.nav = AppMgrNav::Settings);
        main_rt.frame(0.0);
        assert!(main_rt.find("appmgr-settings-page").is_some());

        // Verify remaining 6 dedicated sample states.
        let checks = [
            (sample_filter_menu_open_state(dark, rt_mode), "appmgr-filter-menu"),
            (sample_uninstall_wizard_state(dark, rt_mode), "appmgr-uninstall-sheet"),
            (sample_migrate_state(dark, rt_mode), "appmgr-migrate-sheet"),
            (sample_startup_state(dark, rt_mode), "appmgr-startup-page"),
            (sample_privacy_state(dark, rt_mode), "appmgr-privacy-page"),
            (sample_quarantine_state(dark, rt_mode), "appmgr-quarantine-page"),
        ];
        for (st, expected_key) in checks {
            let mut rt = Runtime::new(st, app_manager_view, NANOAPPMGR_DEFAULT_SIZE, Env::new(dark, 1.0));
            rt.frame(0.0);
            assert!(rt.find(expected_key).is_some(), "missing {expected_key} in dark={dark} rt={rt_mode}");
        }
    }
}

#[test]
fn nav_apps_renamed_and_permissions_and_drive_picker_work() {
    use super::model::{MigrationDriveOption, PermissionKind};

    assert_eq!(app_mgr_strings(UiLocale::ZhCn).nav_apps, "应用管理与卸载");
    assert_eq!(app_mgr_strings(UiLocale::ZhCn).move_to_d_drive, "搬家");
    assert_eq!(PermissionKind::ALL_APP_PERMISSIONS.len(), 27);

    let mut state = sample_main_state(false, false);
    state.migration_volumes = vec![
        MigrationDriveOption {
            drive_letter: "C".into(),
            root_path: r"C:\".into(),
            label: "OS".into(),
            free_mb: 90 * 1024,
            total_mb: 512 * 1024,
            is_system_drive: true,
        },
        MigrationDriveOption {
            drive_letter: "D".into(),
            root_path: r"D:\".into(),
            label: "Data".into(),
            free_mb: 340 * 1024,
            total_mb: 1024 * 1024,
            is_system_drive: false,
        },
    ];

    // Toggle run-as-admin & notifications permission optimistically.
    let captured: Arc<Mutex<Vec<AppMgrAction>>> = Arc::new(Mutex::new(Vec::new()));
    let cap_clone = Arc::clone(&captured);
    state.on_action = Some(Arc::new(move |act| cap_clone.lock().unwrap().push(act)));

    state.toggle_run_as_admin("wechat");
    assert!(state.apps.iter().find(|a| a.id == "wechat").unwrap().run_as_admin);
    state.toggle_permission("wechat", PermissionKind::Notifications);
    let notif = state
        .apps
        .iter()
        .find(|a| a.id == "wechat")
        .unwrap()
        .permissions
        .iter()
        .find(|p| p.kind == PermissionKind::Notifications)
        .expect("optimistic notifications record");
    assert!(!notif.allowed);

    // Open migrate sheet and allow selecting system drive C: explicitly.
    state.open_migrate_sheet("wechat");
    state.select_migration_drive("C");
    let AppMgrSheet::Migrate(ref mig) = state.sheet else {
        panic!("expected Migrate sheet");
    };
    assert_eq!(mig.selected_drive, "C");
    assert!(mig.target_path.starts_with(r"C:\NanoAppData\"));

    let actions = captured.lock().unwrap();
    assert!(actions.iter().any(|a| matches!(
        a,
        AppMgrAction::ToggleRunAsAdmin { app_id, enabled: true } if app_id == "wechat"
    )));
    assert!(actions.iter().any(|a| matches!(
        a,
        AppMgrAction::TogglePermission { app_id, kind: PermissionKind::Notifications, allowed: false }
            if app_id == "wechat"
    )));
}

#[test]
fn app_mgr_strings_four_locales_have_no_simplified_or_cjk_leakage() {
    const SIMPLIFIED_ONLY: &[char] = &[
        '蓝', '备', '对', '码', '开', '统', '设', '败', '无', '发', '断', '连', '线', '离',
        '显', '变', '请', '组', '选', '邮', '账', '号', '历', '编', '译', '错', '误', '预',
        '检', '远', '脚', '录', '创', '装', '删', '关', '闭', '启', '暂', '贴', '图', '读',
        '网', '络', '项', '执', '绪', '储', '触', '额', '热', '载', '击', '诊', '资', '复',
        '写', '识', '键', '顶', '简', '体', '国', '该', '为', '传', '异', '态', '仅', '进',
        '点', '并', '经', '从', '后', '动', '这', '个', '还', '没', '现', '应', '权', '残',
        '盘', '护', '软', '迁',
    ];
    let en_dump = format!("{:?}", app_mgr_strings(UiLocale::EnUs));
    assert!(
        !en_dump.chars().any(|c| matches!(
            c as u32,
            0x3000..=0x303F | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF
        )),
        "EnUs AppMgrStrings leaked CJK characters"
    );
    for locale in [UiLocale::ZhTw, UiLocale::ZhHk] {
        let dump = format!("{:?}", app_mgr_strings(locale));
        let leaked: Vec<char> = dump
            .chars()
            .filter(|c| SIMPLIFIED_ONLY.contains(c))
            .collect();
        assert!(
            leaked.is_empty(),
            "{locale:?} AppMgrStrings leaked Simplified Hanzi: {leaked:?}"
        );
    }
}
