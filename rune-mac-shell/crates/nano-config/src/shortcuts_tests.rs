use std::collections::HashSet;
use std::path::Path;

use crate::shortcuts::*;

#[test]
fn default_bindings_use_alt_shortcuts() {
    let cfg = ShortcutSettings::default();
    assert_eq!(cfg.open_dock.chord, "Alt+D");
    assert_eq!(cfg.open_tray.chord, "Alt+T");
    assert_eq!(cfg.open_launcher.chord, "Alt+Z");
    assert_eq!(cfg.open_notifications.chord, "Alt+H");
    assert_eq!(cfg.open_spotlight.chord, "Alt+Q");
    assert_eq!(cfg.radial_menu.chord, "Alt+MiddleHold");
    assert_eq!(cfg.open_files.chord, "Alt+E");
    assert_eq!(cfg.capture_screenshot.chord, "Ctrl+Shift+S");
    assert_eq!(cfg.open_monitor.chord, "Alt+M");
    assert_eq!(cfg.open_shot_history.chord, "Alt+Shift+H");
    assert_eq!(cfg.open_search.chord, "Alt+F");
    assert_eq!(cfg.open_archive.chord, "Alt+Shift+A");
    assert_eq!(cfg.open_app_manager.chord, "Alt+U");
    assert_eq!(cfg.toggle_island.chord, "Alt+I");
    assert!(
        cfg.open_archive.enabled && cfg.open_app_manager.enabled && cfg.toggle_island.enabled
    );
    assert_eq!(SHORTCUT_ACTION_COUNT, 14);
    assert_eq!(ShortcutAction::ALL[11], ShortcutAction::OpenArchive);
    assert_eq!(ShortcutAction::ALL[12], ShortcutAction::OpenAppManager);
    assert_eq!(ShortcutAction::ALL[13], ShortcutAction::ToggleIsland);
    assert_eq!(ShortcutAction::ToggleIsland.index(), 13);
    assert_eq!(
        ShortcutAction::from_index(13),
        Some(ShortcutAction::ToggleIsland)
    );
    assert_eq!(ShortcutAction::from_index(14), None);
    assert_eq!(ShortcutAction::ToggleIsland.default_chord(), "Alt+I");
    assert_eq!(cfg.binding(ShortcutAction::ToggleIsland).chord, "Alt+I");
    let legacy: ShortcutSettings = serde_json::from_str("{}").expect("legacy json");
    assert_eq!(legacy.open_archive.chord, "Alt+Shift+A");
    assert_eq!(legacy.open_app_manager.chord, "Alt+U");
    assert_eq!(legacy.toggle_island.chord, "Alt+I");
    assert_eq!(
        cfg.toggle_island.parsed(),
        Some(ParsedShortcut {
            modifiers: SHORTCUT_MOD_ALT,
            trigger: ShortcutTrigger::Key(b'I' as u32),
        })
    );
    assert_eq!(
        cfg.radial_menu.parsed(),
        Some(ParsedShortcut {
            modifiers: SHORTCUT_MOD_ALT,
            trigger: ShortcutTrigger::MiddleMouseHold,
        })
    );
}

#[test]
fn print_screen_and_function_keys_parse_and_format_canonically() {
    assert_eq!(vk_canonical_name(0x2C), "PrintScreen");
    let f1 = parse_shortcut_chord("F1").expect("standalone F1 allowed");
    assert_eq!((f1.modifiers, f1.canonical_string()), (0, "F1".to_owned()));
    let prt = parse_shortcut_chord("PrintScreen").expect("standalone PrintScreen allowed");
    assert_eq!(prt.canonical_string(), "PrintScreen");
    for spec in [
        "ctrl+PrintScreen",
        "CTRL + prtsc",
        "Control+Snapshot",
        "ctrl+print_screen",
    ] {
        let parsed = parse_shortcut_chord(spec).expect("valid print screen chord");
        assert_eq!(parsed.modifiers, SHORTCUT_MOD_CTRL);
        assert_eq!(parsed.trigger, ShortcutTrigger::Key(0x2C));
        assert_eq!(parsed.canonical_string(), "Ctrl+PrintScreen");
    }
}

#[test]
fn legacy_json_migrates_and_all_actions_roundtrip() {
    assert_eq!(SHORTCUT_ACTION_COUNT, 14);
    assert_eq!(ShortcutAction::ALL.len(), 14);
    let mut seen_defaults = HashSet::new();
    let wechat_capture = parse_shortcut_chord("Alt+A").expect("Alt+A parses");
    for (idx, action) in ShortcutAction::ALL.into_iter().enumerate() {
        assert_eq!(action.index(), idx);
        assert_eq!(ShortcutAction::from_index(idx), Some(action));
        let parsed =
            parse_shortcut_chord(action.default_chord()).expect("default chord must parse");
        assert_ne!(
            parsed, wechat_capture,
            "default chord for {action:?} must not collide with WeChat Alt+A screenshot"
        );
        assert!(
            seen_defaults.insert(parsed),
            "duplicate default chord {:?} for {action:?}",
            action.default_chord()
        );
    }
    assert_eq!(ShortcutAction::from_index(14), None);

    let legacy_json = r#"{"open_dock":{"enabled":false,"chord":"Ctrl+D"},"capture_region":{"enabled":true,"chord":"F1"}}"#;
    let mut settings: ShortcutSettings =
        serde_json::from_str(legacy_json).expect("deserialize legacy shortcuts");
    assert!(!settings.open_dock.enabled);
    assert_eq!(settings.open_dock.chord, "Ctrl+D");
    assert_eq!(settings.capture_screenshot.chord, "F1");
    assert_eq!(settings.open_monitor.chord, "Alt+M");
    assert_eq!(settings.open_archive.chord, "Alt+Shift+A");
    assert_eq!(settings.open_app_manager.chord, "Alt+U");
    assert_eq!(settings.toggle_island.chord, "Alt+I");

    settings.capture_screenshot.chord = "invalid".to_owned();
    settings.open_app_manager.chord = "bad".to_owned();
    settings.toggle_island.chord = "bad".to_owned();
    settings.normalize();
    assert_eq!(settings.capture_screenshot.chord, "Ctrl+Shift+S");
    assert_eq!(settings.open_app_manager.chord, "Alt+U");
    assert_eq!(settings.toggle_island.chord, "Alt+I");

    settings.reset_bindings_to_default();
    assert_eq!(settings.open_dock.chord, "Alt+D");
    assert!(settings.open_dock.enabled);
    assert_eq!(settings.binding(ShortcutAction::ToggleIsland).chord, "Alt+I");
}

#[test]
fn parse_and_format_chords_rejects_unmodified_keys() {
    assert!(parse_shortcut_chord("D").is_none());
    assert!(parse_shortcut_chord("Alt").is_none());
    let parsed = parse_shortcut_chord("shift + alt + f5").expect("valid chord");
    assert_eq!(parsed.canonical_string(), "Alt+Shift+F5");
    let wheel = parse_shortcut_chord("ctrl+alt+wheelhold").expect("valid middle hold");
    assert_eq!(wheel.canonical_string(), "Ctrl+Alt+MiddleHold");
}

#[test]
fn radial_checkbox_ordering_and_archive_builtin_work() {
    assert_eq!(RADIAL_BUILTIN_IDS.len(), 8);
    let mut radial = RadialMenuConfig::default();
    assert_eq!(radial.selected_ids.len(), 4);
    assert!(radial.contains_item(RADIAL_BUILTIN_SEARCH));
    assert!(radial.contains_item(RADIAL_BUILTIN_ARCHIVE));
    assert!(radial.contains_item(RADIAL_BUILTIN_APPMGR));
    assert!(!radial.toggle_selected(RADIAL_BUILTIN_APPMGR));
    assert!(radial.toggle_selected(RADIAL_BUILTIN_TASKMGR));
    assert_eq!(
        radial.selected_ids,
        vec![
            RADIAL_BUILTIN_EXPLORER,
            RADIAL_BUILTIN_CONTROL,
            RADIAL_BUILTIN_SETTINGS
        ]
    );
    assert!(radial.toggle_selected(RADIAL_BUILTIN_APPMGR));
    assert_eq!(radial.slot_index_of(RADIAL_BUILTIN_APPMGR), Some(3));
    radial.normalize();
    assert_eq!(radial.slot_index_of(RADIAL_BUILTIN_APPMGR), Some(3));
}

#[test]
fn radial_custom_items_accept_exe_and_lnk_only() {
    let mut radial = RadialMenuConfig::default();
    radial.selected_ids.truncate(2);
    assert!(radial.add_custom_path(Path::new("C:\\notes.txt")).is_none());
    let id = radial
        .add_custom_path(Path::new("C:\\Tools\\MyApp.lnk"))
        .expect("lnk accepted");
    assert_eq!(radial.custom_items.len(), 1);
    assert_eq!(radial.custom_items[0].title, "MyApp");
    assert_eq!(radial.slot_index_of(&id), Some(2));
    radial.remove_custom_item(&id);
    assert!(radial.custom_items.is_empty());
    assert_eq!(radial.slot_index_of(&id), None);
}
