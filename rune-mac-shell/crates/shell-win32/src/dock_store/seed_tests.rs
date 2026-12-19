use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::dock_store::{
    PinStore, SHELL_SETTINGS_SCHEMA_VERSION, decode_settings_json, encode_pins_json,
    encode_settings_json,
};
use crate::window_tracker::{
    PinnedShortcut, RunningWindowInfo, merge_pinned_and_running,
};

use super::dedup::deduplicate_pins_in_place;
use super::launchpad_layout::{Item, Layout};
use super::seed::{
    DEFAULT_RECENT_SEED_LIMIT, decode_rot13, is_excluded_recent_candidate, merge_seed_pins,
    parse_guid_braced, parse_userassist_record,
};

#[test]
fn dock_seed_rot13_userassist_and_taskbar_plus_recent_dedup() {
    assert_eq!(decode_rot13("ZFRqtr"), "MSEdge");
    assert_eq!(
        decode_rot13("HRZR_PGYPHNPbhag:pgbe"),
        "UEME_CTLCUACount:ctor"
    );

    let mut blob = vec![0u8; 72];
    blob[4..8].copy_from_slice(&42u32.to_le_bytes());
    blob[60..68].copy_from_slice(&134_419_634_021_710_000u64.to_le_bytes());
    assert_eq!(
        parse_userassist_record(&blob),
        Some((134_419_634_021_710_000u64, 42u32))
    );
    assert_eq!(parse_userassist_record(&[0u8; 32]), None);

    assert!(parse_guid_braced("{0139D44E-6AFE-49F2-8690-3DAFCAE6FFB8}").is_some());
    assert!(parse_guid_braced("not-a-guid").is_none());

    assert!(is_excluded_recent_candidate("UEME_CTLCUACount:ctor", None));
    assert!(is_excluded_recent_candidate(
        "Magnify",
        Some(Path::new(r"C:\Windows\System32\magnify.exe"))
    ));
    assert!(is_excluded_recent_candidate(
        "Setup",
        Some(Path::new(r"C:\Users\me\Downloads\NanoDock-Setup.exe"))
    ));
    assert!(!is_excluded_recent_candidate(
        "Weixin",
        Some(Path::new(r"C:\Program Files\Tencent\Weixin\Weixin.exe"))
    ));

    let mk = |id: &str, title: &str, exe: &str, lnk: &str| PinnedShortcut {
        app_id: id.into(),
        title: title.into(),
        exe_path: Some(PathBuf::from(exe)),
        launch_path: PathBuf::from(lnk),
        profile_directory: None,
    };
    let finder = mk(
        r"c:\windows\explorer.exe",
        "Finder",
        r"C:\Windows\explorer.exe",
        r"C:\Windows\explorer.exe",
    );
    let taskbar = vec![
        mk(
            "msedge",
            "Microsoft Edge",
            r"C:\Program Files\Edge\msedge.exe",
            r"C:\TaskBar\Edge.lnk",
        ),
        // Real-world Windows Taskbar `File Explorer.lnk` has `exe_path: None` (CLSID shortcut)
        // and MUST still deduplicate against `Finder`.
        PinnedShortcut {
            app_id: "microsoft.windows.explorer".into(),
            title: "File Explorer".into(),
            exe_path: None,
            launch_path: PathBuf::from(r"C:\TaskBar\File Explorer.lnk"),
            profile_directory: None,
        },
        // Localized Chinese Taskbar Explorer shortcut with empty AUMID also deduplicates.
        PinnedShortcut {
            app_id: r"c:\taskbar\文件资源管理器.lnk".into(),
            title: "文件资源管理器".into(),
            exe_path: None,
            launch_path: PathBuf::from(r"C:\TaskBar\文件资源管理器.lnk"),
            profile_directory: None,
        },
    ];
    let mut recents = vec![
        // Overlaps with taskbar Edge via exe_path despite different app_id & lnk path.
        mk(
            "edge.startmenu",
            "Edge",
            r"C:\Program Files\Edge\msedge.exe",
            r"C:\StartMenu\Edge.lnk",
        ),
    ];
    for idx in 0..14 {
        recents.push(mk(
            &format!("app.{idx}"),
            &format!("App {idx}"),
            &format!(r"C:\Apps\app_{idx}.exe"),
            &format!(r"C:\StartMenu\app_{idx}.lnk"),
        ));
    }

    let merged = merge_seed_pins(
        Some(finder.clone()),
        taskbar,
        recents.clone(),
        Vec::new(),
        DEFAULT_RECENT_SEED_LIMIT,
    );
    // Finder + 1 unique taskbar pin (Edge) + 9 recent apps = 10 non-Finder apps (11 total).
    assert_eq!(merged.len(), 11);
    assert_eq!(merged[0].title, "Finder");
    assert_eq!(merged[1].app_id, "msedge");
    assert_eq!(merged[2].app_id, "app.0");
    assert_eq!(merged[10].app_id, "app.8");

    // When Taskbar already has >= 10 apps, no extra UserAssist apps are appended.
    let full_taskbar: Vec<PinnedShortcut> = (0..10)
        .map(|i| {
            mk(
                &format!("tb.{i}"),
                &format!("TB {i}"),
                &format!(r"C:\TB\tb_{i}.exe"),
                &format!(r"C:\TaskBar\tb_{i}.lnk"),
            )
        })
        .collect();
    let capped = merge_seed_pins(
        Some(finder.clone()),
        full_taskbar,
        recents.clone(),
        Vec::new(),
        DEFAULT_RECENT_SEED_LIMIT,
    );
    assert_eq!(capped.len(), 11);
    assert!(capped.iter().all(|p| !p.app_id.starts_with("app.")));

    // When Taskbar is empty, recent 10 apps still populate the Dock cleanly.
    let no_taskbar = merge_seed_pins(
        Some(finder.clone()),
        Vec::new(),
        recents,
        Vec::new(),
        DEFAULT_RECENT_SEED_LIMIT,
    );
    assert_eq!(no_taskbar.len(), 11);
    assert_eq!(no_taskbar[0].title, "Finder");
    assert_eq!(no_taskbar[1].app_id, "edge.startmenu");

    // When both Taskbar and recents are empty, fallback essentials populate the Dock.
    let fallback = vec![mk(
        "fallback.edge",
        "Microsoft Edge",
        r"C:\Program Files\Edge\msedge.exe",
        r"C:\StartMenu\Edge.lnk",
    )];
    let from_fallback = merge_seed_pins(
        Some(finder),
        Vec::new(),
        Vec::new(),
        fallback,
        DEFAULT_RECENT_SEED_LIMIT,
    );
    assert_eq!(from_fallback.len(), 2);
    assert_eq!(from_fallback[1].app_id, "fallback.edge");
}

#[test]
fn launchpad_layout_groups_utilities_and_migrates_legacy_system_folder() {
    let mut layout = Layout::default();
    layout.reconcile(["wechat", "regedit", "chrome", "taskmgr", "powershell"]);
    let utils: HashSet<&str> = ["regedit", "taskmgr", "powershell"].into_iter().collect();
    assert!(layout.group_utilities_and_tools(&utils, "实用程序与工具"));
    assert!(layout.utilities_grouped());
    assert_eq!(
        layout.items(),
        &[
            Item::App("wechat".into()),
            Item::App("chrome".into()),
            Item::Folder {
                name: "实用程序与工具".into(),
                apps: vec!["regedit".into(), "taskmgr".into(), "powershell".into()],
            },
        ]
    );

    // Legacy "系统设置" folder smoothly migrates & absorbs newly matched Windows tools.
    let mut legacy = Layout::default();
    legacy.reconcile(["wechat", "settings", "taskmgr", "regedit", "chrome"]);
    let old_sys: HashSet<&str> = ["settings", "taskmgr"].into_iter().collect();
    assert!(legacy.group_system_apps(&old_sys, "系统设置"));
    assert!(!legacy.utilities_grouped());
    let new_utils: HashSet<&str> = ["settings", "taskmgr", "regedit"].into_iter().collect();
    assert!(legacy.group_utilities_and_tools(&new_utils, "实用程序与工具"));
    assert!(legacy.utilities_grouped());
    assert_eq!(
        legacy.items(),
        &[
            Item::App("wechat".into()),
            Item::Folder {
                name: "实用程序与工具".into(),
                apps: vec!["settings".into(), "taskmgr".into(), "regedit".into()],
            },
            Item::App("chrome".into()),
        ]
    );
}

#[test]
fn dock_and_launcher_source_preferences_defaults_and_clamping() {
    use super::ShellSettings;

    let defaults = ShellSettings::default();
    assert_eq!(defaults.preferences.dock_source, 0, "Dock defaults to Taskbar + frequent apps");
    assert_eq!(defaults.preferences.source, 1, "Launchpad defaults to All apps (Start Menu + Desktop + Store)");

    let mut out_of_range = defaults;
    out_of_range.preferences.dock_source = 99;
    out_of_range.preferences.source = 99;
    let normalized = out_of_range.normalized();
    assert_eq!(normalized.preferences.dock_source, 2);
    assert_eq!(normalized.preferences.source, 3);
}

#[test]
fn dock_pin_dedup_self_heals_finder_explorer_squirrel_msix_and_keeps_profiles() {
    let dir = tempfile::tempdir().expect("tempdir");
    let pins_path = dir.path().join("dock_pins.json");

    let dirty = vec![
        PinnedShortcut {
            app_id: r"c:\windows\explorer.exe".into(),
            title: "Finder".into(),
            exe_path: Some(PathBuf::from(r"C:\Windows\explorer.exe")),
            launch_path: PathBuf::from(r"C:\Windows\explorer.exe"),
            profile_directory: None,
        },
        PinnedShortcut {
            app_id: "microsoft.windows.explorer".into(),
            title: "File Explorer".into(),
            exe_path: None,
            launch_path: PathBuf::from(r"C:\TaskBar\File Explorer.lnk"),
            profile_directory: None,
        },
        PinnedShortcut {
            app_id: "com.squirrel.discord.discord".into(),
            title: "Discord".into(),
            exe_path: Some(PathBuf::from(r"C:\Users\me\AppData\Local\Discord\Update.exe")),
            launch_path: PathBuf::from(r"C:\StartMenu\Discord.lnk"),
            profile_directory: None,
        },
        PinnedShortcut {
            app_id: r"c:\users\me\appdata\local\discord\app-1.0.9163\discord.exe".into(),
            title: "Discord".into(),
            exe_path: Some(PathBuf::from(
                r"C:\Users\me\AppData\Local\Discord\app-1.0.9163\Discord.exe",
            )),
            launch_path: PathBuf::from(
                r"C:\Users\me\AppData\Local\Discord\app-1.0.9163\Discord.exe",
            ),
            profile_directory: None,
        },
        PinnedShortcut {
            app_id: "microsoft.windowsterminal_8wekyb3d8bbwe!app".into(),
            title: "Terminal".into(),
            exe_path: Some(PathBuf::from(
                r"C:\Users\me\AppData\Local\Microsoft\WindowsApps\wt.exe",
            )),
            launch_path: PathBuf::from(r"shell:AppsFolder\Microsoft.WindowsTerminal_8wekyb3d8bbwe!App"),
            profile_directory: None,
        },
        PinnedShortcut {
            app_id: r"c:\program files\windowsapps\microsoft.windowsterminal_1.22.0_x64__8wekyb3d8bbwe\windowsterminal.exe".into(),
            title: "Windows Terminal".into(),
            exe_path: Some(PathBuf::from(
                r"C:\Program Files\WindowsApps\Microsoft.WindowsTerminal_1.22.0_x64__8wekyb3d8bbwe\WindowsTerminal.exe",
            )),
            launch_path: PathBuf::from(r"C:\TaskBar\Windows Terminal.lnk"),
            profile_directory: None,
        },
        // Distinct Chromium profiles must stay separate.
        PinnedShortcut {
            app_id: "chrome::profile=default".into(),
            title: "Chrome (Personal)".into(),
            exe_path: Some(PathBuf::from(r"C:\Program Files\Google\Chrome\Application\chrome.exe")),
            launch_path: PathBuf::from(r"C:\Desktop\Chrome Personal.lnk"),
            profile_directory: Some("Default".into()),
        },
        PinnedShortcut {
            app_id: "chrome::profile=profile 1".into(),
            title: "Chrome (Work)".into(),
            exe_path: Some(PathBuf::from(r"C:\Program Files\Google\Chrome\Application\chrome.exe")),
            launch_path: PathBuf::from(r"C:\Desktop\Chrome Work.lnk"),
            profile_directory: Some("Profile 1".into()),
        },
    ];
    std::fs::write(&pins_path, encode_pins_json(&dirty)).expect("write dirty pins");

    let store = PinStore::load_or_seed_at(pins_path.clone(), Vec::new);
    let titles: Vec<&str> = store.pins().iter().map(|p| p.title.as_str()).collect();
    assert_eq!(
        titles,
        vec![
            "Finder",
            "Discord",
            "Terminal",
            "Chrome (Personal)",
            "Chrome (Work)"
        ]
    );

    // Running File Explorer window with `Microsoft.Windows.Explorer` AUMID must attach to Finder.
    let running = vec![RunningWindowInfo {
        hwnd: 0x42,
        title: "Documents".into(),
        app_name: "File Explorer".into(),
        app_id: "Microsoft.Windows.Explorer".into(),
        window_aumid: Some("Microsoft.Windows.Explorer".into()),
        process_aumid: None,
        exe_path: Some(PathBuf::from(r"C:\Windows\explorer.exe")),
        profile_directory: None,
        is_minimized: false,
    }];
    let merged = merge_pinned_and_running(store.pins(), &running, 0x42, &HashSet::new());
    assert_eq!(merged.len(), store.pins().len());
    assert_eq!(merged[0].title, "Finder");
    assert!(merged[0].is_running);

    // Upgrading an earlier `File Explorer.lnk` (`exe_path: None`) with canonical `Finder` preserves Finder.
    let mut swapped = vec![
        PinnedShortcut {
            app_id: "microsoft.windows.explorer".into(),
            title: "File Explorer".into(),
            exe_path: None,
            launch_path: PathBuf::from(r"C:\TaskBar\File Explorer.lnk"),
            profile_directory: None,
        },
        PinnedShortcut {
            app_id: r"c:\windows\explorer.exe".into(),
            title: "Finder".into(),
            exe_path: Some(PathBuf::from(r"C:\Windows\explorer.exe")),
            launch_path: PathBuf::from(r"C:\Windows\explorer.exe"),
            profile_directory: None,
        },
    ];
    assert!(deduplicate_pins_in_place(&mut swapped));
    assert_eq!(swapped.len(), 1);
    assert_eq!(swapped[0].title, "Finder");
}

#[test]
fn settings_schema_v7_migrates_legacy_source_and_sync_desktop() {
    let legacy_json = r#"{
        "schema_version": 6,
        "preferences": {
            "sync_desktop": true,
            "source": 2
        }
    }"#;
    let decoded = decode_settings_json(legacy_json).expect("decode legacy v6");
    assert_eq!(decoded.preferences.source, 1);
    assert_eq!(decoded.preferences.dock_source, 1);
    let reparsed = decode_settings_json(&encode_settings_json(&decoded)).expect("reparse");
    assert_eq!(reparsed.schema_version, SHELL_SETTINGS_SCHEMA_VERSION);
}
