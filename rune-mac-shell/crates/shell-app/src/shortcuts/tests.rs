use std::collections::HashSet;

use shell_ui::UiLocale;
use shell_ui::settings_window::ShortcutStatus;
use shell_win32::{Preferences, ShortcutAction, ShortcutSettings, parse_shortcut_chord};

use super::manager::{is_action_module_enabled, plan_shortcut_registrations};

#[test]
fn disabled_module_actions_never_register_hotkeys_or_claim_conflicts() {
    let mut prefs = Preferences::default();
    prefs.archive.enabled = false;
    prefs.app_manager.enabled = false;
    prefs.shot.enabled = false;
    prefs.files.enabled = false;
    prefs.search.enabled = false;
    prefs.island.enabled = false;

    let mut cfg = ShortcutSettings::default();
    // Simulate a legacy settings.json where OpenArchive still had "Alt+A" (WeChat screenshot)
    // and OpenDock also binds "Alt+A" to verify a disabled module neither registers nor claims.
    cfg.open_archive.enabled = true;
    cfg.open_archive.chord = "Alt+A".to_owned();
    cfg.open_dock.enabled = true;
    cfg.open_dock.chord = "Alt+A".to_owned();

    let plan = plan_shortcut_registrations(&prefs, &cfg, UiLocale::ZhCn, false, |_, _| false);

    let disabled_actions = [
        ShortcutAction::OpenArchive,
        ShortcutAction::OpenAppManager,
        ShortcutAction::CaptureScreenshot,
        ShortcutAction::OpenShotHistory,
        ShortcutAction::OpenFiles,
        ShortcutAction::OpenSearch,
        ShortcutAction::ToggleIsland,
    ];
    for action in disabled_actions {
        assert_eq!(
            plan.statuses[action.index()],
            ShortcutStatus::Disabled,
            "{action:?} must be Disabled when its module is off"
        );
        assert!(
            !plan.pending_specs.iter().any(|(a, _, _, _)| *a == action),
            "{action:?} must not be queued for RegisterHotKey when its module is off"
        );
    }

    // Core actions remain enabled and OpenDock is not blocked by disabled OpenArchive's chord.
    assert!(
        plan.pending_specs
            .iter()
            .any(|(a, _, _, _)| *a == ShortcutAction::OpenDock),
        "OpenDock should remain queued even when sharing a chord with disabled OpenArchive"
    );
    assert!(plan.radial_middle_chord.is_some());
}

#[test]
fn enabled_modules_register_default_shortcuts_without_internal_conflict_or_wechat_alt_a() {
    let mut prefs = Preferences::default();
    prefs.archive.enabled = true;
    prefs.app_manager.enabled = true;
    prefs.shot.enabled = true;
    prefs.files.enabled = true;
    prefs.search.enabled = true;
    prefs.island.enabled = true;

    for action in ShortcutAction::ALL {
        assert!(
            is_action_module_enabled(action, &prefs),
            "{action:?} should be enabled when all modules are enabled"
        );
    }

    let cfg = ShortcutSettings::default();
    let plan = plan_shortcut_registrations(&prefs, &cfg, UiLocale::EnUs, false, |_, _| true);

    let wechat_alt_a = parse_shortcut_chord("Alt+A").expect("Alt+A parses");
    let mut unique_keys = HashSet::new();
    for &(action, _, parsed, _) in &plan.pending_specs {
        assert_ne!(
            parsed, wechat_alt_a,
            "{action:?} default shortcut must not register WeChat Alt+A"
        );
        assert!(
            unique_keys.insert(parsed),
            "duplicate pending hotkey chord for {action:?}"
        );
    }

    // 13 keyboard shortcuts + 1 MiddleMouseHold (RadialMenu).
    assert_eq!(plan.pending_specs.len(), 13);
    assert!(plan.radial_middle_chord.is_some());
    assert!(
        plan.pending_specs
            .iter()
            .any(|(a, _, _, _)| *a == ShortcutAction::OpenArchive),
        "OpenArchive should register when archive.enabled is true"
    );
    assert!(
        plan.pending_specs
            .iter()
            .any(|(a, _, _, _)| *a == ShortcutAction::ToggleIsland),
        "ToggleIsland should register when island.enabled is true"
    );
}
