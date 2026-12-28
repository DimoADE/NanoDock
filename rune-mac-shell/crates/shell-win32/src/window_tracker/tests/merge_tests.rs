#[test]
fn merge_pinned_and_running_deduplicates_and_groups() {
    let pinned = vec![
        PinnedShortcut {
            app_id: "chrome".into(),
            title: "Google Chrome".into(),
            exe_path: Some(PathBuf::from(r"C:\Program Files\Google\Chrome\chrome.exe")),
            launch_path: PathBuf::from(r"C:\Users\me\TaskBar\Google Chrome.lnk"),
            profile_directory: None,
        },
        PinnedShortcut {
            app_id: r"c:\windows\notepad.exe".into(),
            title: "Notepad".into(),
            exe_path: Some(PathBuf::from(r"C:\Windows\notepad.exe")),
            launch_path: PathBuf::from(r"C:\Users\me\TaskBar\Notepad.lnk"),
            profile_directory: None,
        },
    ];

    let running = vec![
        // Matches pinned Chrome by exe_path even with different case and \\?\ prefix!
        RunningWindowInfo {
            hwnd: 101,
            app_id: "Chrome.CustomAumid".into(),
            window_aumid: None,
            process_aumid: None,
            title: "Docs - Google Chrome".into(),
            app_name: "Google Chrome".into(),
            exe_path: Some(PathBuf::from(
                r"\\?\C:\Program Files\Google\Chrome\CHROME.EXE",
            )),
            profile_directory: None,
            is_minimized: false,
        },
        // Second Chrome window groups into the same pinned entry
        RunningWindowInfo {
            hwnd: 102,
            app_id: "chrome".into(),
            window_aumid: None,
            process_aumid: None,
            title: "GitHub - Google Chrome".into(),
            app_name: "Google Chrome".into(),
            exe_path: Some(PathBuf::from(r"C:\Program Files\Google\Chrome\chrome.exe")),
            profile_directory: None,
            is_minimized: false,
        },
        // Unpinned running app (two windows grouped together)
        RunningWindowInfo {
            hwnd: 201,
            app_id: "microsoft.windowsterminal_8wekyb3d8bbwe!app".into(),
            window_aumid: None,
            process_aumid: None,
            title: "PowerShell".into(),
            app_name: "Terminal".into(),
            exe_path: Some(PathBuf::from(r"C:\Windows\wt.exe")),
            profile_directory: None,
            is_minimized: true,
        },
        RunningWindowInfo {
            hwnd: 202,
            app_id: "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App".into(),
            window_aumid: None,
            process_aumid: None,
            title: "WSL".into(),
            app_name: "Terminal".into(),
            exe_path: Some(PathBuf::from(r"C:\Windows\wt.exe")),
            profile_directory: None,
            is_minimized: false,
        },
    ];

    let mut flashing = HashSet::new();
    flashing.insert(202);

    let merged = merge_pinned_and_running(&pinned, &running, 102, &flashing);
    assert_eq!(merged.len(), 3);

    // Pinned Chrome merged with both windows, active
    assert_eq!(merged[0].title, "Google Chrome");
    assert!(merged[0].is_pinned);
    assert!(merged[0].is_running);
    assert!(merged[0].is_active);
    assert!(!merged[0].is_flashing);
    assert_eq!(merged[0].hwnds, vec![101, 102]);
    assert_eq!(merged[0].windows.len(), 2);
    assert!(!merged[0].windows[0].is_active);
    assert!(merged[0].windows[1].is_active);

    // Pinned Notepad not running
    assert_eq!(merged[1].title, "Notepad");
    assert!(merged[1].is_pinned);
    assert!(!merged[1].is_running);
    assert!(!merged[1].is_active);
    assert!(merged[1].hwnds.is_empty());
    assert!(merged[1].windows.is_empty());

    // Unpinned Terminal grouped and flashing
    assert_eq!(merged[2].title, "Terminal");
    assert!(!merged[2].is_pinned);
    assert!(merged[2].is_running);
    assert!(!merged[2].is_active);
    assert!(merged[2].is_flashing);
    assert_eq!(merged[2].hwnds, vec![201, 202]);
    assert!(merged[2].windows[0].is_minimized);
    assert!(!merged[2].windows[1].is_minimized);
}


#[test]
fn helper_process_steamwebhelper_groups_into_steam_without_duplicate_icon() {
    let helper_path = Path::new(
        r"C:\Program Files (x86)\Steam\bin\cef\cef.win7x64\steamwebhelper.exe",
    );
    assert_eq!(
        normalize_helper_exe_path(helper_path),
        Some(PathBuf::from(r"C:\Program Files (x86)\Steam\steam.exe"))
    );

    let pinned = vec![PinnedShortcut {
        app_id: "valve.steam".into(),
        title: "Steam".into(),
        exe_path: Some(PathBuf::from(r"C:\Program Files (x86)\Steam\steam.exe")),
        launch_path: PathBuf::from(r"C:\Users\me\TaskBar\Steam.lnk"),
        profile_directory: None,
    }];
    let running = vec![
        RunningWindowInfo {
            hwnd: 501,
            app_id: r"c:\program files (x86)\steam\bin\cef\cef.win7x64\steamwebhelper.exe"
                .into(),
            window_aumid: None,
            process_aumid: None,
            title: "Steam".into(),
            app_name: "Steamwebhelper".into(),
            exe_path: Some(helper_path.to_path_buf()),
            profile_directory: None,
            is_minimized: false,
        },
        RunningWindowInfo {
            hwnd: 502,
            app_id: "valve.steam".into(),
            window_aumid: None,
            process_aumid: None,
            title: "Friends List".into(),
            app_name: "Steam".into(),
            exe_path: Some(PathBuf::from(r"C:\Program Files (x86)\Steam\steam.exe")),
            profile_directory: None,
            is_minimized: false,
        },
    ];

    let merged = merge_pinned_and_running(&pinned, &running, 501, &HashSet::new());
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].title, "Steam");
    assert!(merged[0].is_pinned);
    assert!(merged[0].is_running);
    assert!(merged[0].is_active);
    assert_eq!(merged[0].hwnds, vec![501, 502]);
    assert_eq!(merged[0].windows.len(), 2);

    // Unpinned case: steamwebhelper arrives BEFORE steam.exe -> still single "Steam" icon!
    let merged_unpinned = merge_pinned_and_running(&[], &running, 501, &HashSet::new());
    assert_eq!(merged_unpinned.len(), 1);
    assert_eq!(merged_unpinned[0].title, "Steam");
    assert_eq!(
        merged_unpinned[0].exe_path,
        Some(PathBuf::from(r"C:\Program Files (x86)\Steam\steam.exe"))
    );
    assert_eq!(merged_unpinned[0].hwnds, vec![501, 502]);
}


#[test]
fn multi_profile_chrome_pins_do_not_collapse_across_profiles() {
    assert_eq!(
        extract_profile_directory_arg(r#""C:\Chrome\chrome.exe" --profile-directory="Profile 1" --new-window"#),
        Some("profile 1".to_string())
    );
    assert_eq!(
        extract_profile_directory_arg(r"--profile-directory=Default"),
        Some("default".to_string())
    );

    let chrome_exe = r"C:\Program Files\Google\Chrome\chrome.exe";
    let pinned = vec![
        PinnedShortcut {
            app_id: format!(r"{}::profile=default", chrome_exe.to_ascii_lowercase()),
            title: "Chrome Personal".into(),
            exe_path: Some(PathBuf::from(chrome_exe)),
            launch_path: PathBuf::from(r"C:\Pins\ChromePersonal.lnk"),
            profile_directory: Some("default".into()),
        },
        PinnedShortcut {
            app_id: format!(r"{}::profile=profile 1", chrome_exe.to_ascii_lowercase()),
            title: "Chrome Work".into(),
            exe_path: Some(PathBuf::from(chrome_exe)),
            launch_path: PathBuf::from(r"C:\Pins\ChromeWork.lnk"),
            profile_directory: Some("profile 1".into()),
        },
    ];
    let running = vec![
        RunningWindowInfo {
            hwnd: 1001,
            app_id: "Chrome".into(),
            window_aumid: None,
            process_aumid: None,
            title: "Work Docs".into(),
            app_name: "Chrome".into(),
            exe_path: Some(PathBuf::from(chrome_exe)),
            profile_directory: Some("Profile 1".into()),
            is_minimized: false,
        },
        RunningWindowInfo {
            hwnd: 1002,
            app_id: "Chrome".into(),
            window_aumid: None,
            process_aumid: None,
            title: "Personal".into(),
            app_name: "Chrome".into(),
            exe_path: Some(PathBuf::from(chrome_exe)),
            profile_directory: Some("Default".into()),
            is_minimized: false,
        },
    ];
    let merged = merge_pinned_and_running(&pinned, &running, 1001, &HashSet::new());
    assert_eq!(merged.len(), 2);
    assert_eq!(merged[0].hwnds, vec![1002]);
    assert!(!merged[0].is_active);
    assert_eq!(merged[1].hwnds, vec![1001]);
    assert!(merged[1].is_active);
}


#[test]
fn query_process_exe_and_aumid_cache_returns_consistent_identity_for_self() {
    let self_pid = unsafe { GetCurrentProcessId() };
    let first = query_process_exe_and_aumid(self_pid);
    assert!(first.0.is_some(), "current test process must resolve exe path");
    for _ in 0..10 {
        let next = query_process_exe_and_aumid(self_pid);
        assert_eq!(next, first);
    }
}


#[test]
fn dock_order_tracker_merge_with_recents_promotes_in_place_without_shifting_pins() {
    let pinned = vec![PinnedShortcut {
        app_id: "pinned.a".into(),
        title: "Pinned A".into(),
        exe_path: Some(PathBuf::from(r"C:\Apps\A\a.exe")),
        launch_path: PathBuf::from(r"C:\Pins\A.lnk"),
        profile_directory: None,
    }];
    let recents = vec![
        crate::dock_store::RecentAppRecord {
            app_id: "recent.one".into(),
            title: "Recent One".into(),
            exe_path: Some(PathBuf::from(r"C:\Apps\R1\r1.exe")),
            launch_path: Some(PathBuf::from(r"C:\Apps\R1\r1.exe")),
        },
        crate::dock_store::RecentAppRecord {
            app_id: "recent.two".into(),
            title: "Recent Two".into(),
            exe_path: Some(PathBuf::from(r"C:\Apps\R2\r2.exe")),
            launch_path: Some(PathBuf::from(r"C:\Apps\R2\r2.exe")),
        },
    ];

    let mut tracker = DockOrderTracker::new();
    let idle = tracker.merge_with_recents(&pinned, &recents, &[], 0, &HashSet::new());
    assert_eq!(idle.len(), 3);
    assert!(idle[0].is_pinned && !idle[0].is_running);
    assert!(!idle[1].is_pinned && !idle[1].is_running && idle[1].app_id == "recent.one");
    assert!(!idle[2].is_pinned && !idle[2].is_running && idle[2].app_id == "recent.two");

    // Launch `recent.two` -> promotes in-place at index 2 without jumping or duplicating!
    let win_r2 = RunningWindowInfo {
        hwnd: 9002,
        app_id: "recent.two".into(),
        window_aumid: None,
        process_aumid: None,
        title: "Recent Two Window".into(),
        app_name: "Recent Two".into(),
        exe_path: Some(PathBuf::from(r"C:\Apps\R2\r2.exe")),
        profile_directory: None,
        is_minimized: false,
    };
    let win_extra = RunningWindowInfo {
        hwnd: 9003,
        app_id: "unpinned.extra".into(),
        window_aumid: None,
        process_aumid: None,
        title: "Extra".into(),
        app_name: "Extra".into(),
        exe_path: Some(PathBuf::from(r"C:\Apps\Extra\extra.exe")),
        profile_directory: None,
        is_minimized: false,
    };
    let active = tracker.merge_with_recents(
        &pinned,
        &recents,
        &[win_extra, win_r2],
        9002,
        &HashSet::new(),
    );
    assert_eq!(active.len(), 4);
    assert_eq!(active[0].app_id, "pinned.a");
    assert_eq!(active[1].app_id, "recent.one");
    assert!(!active[1].is_running);
    assert_eq!(active[2].app_id, "recent.two");
    assert!(active[2].is_running && active[2].is_active);
    assert_eq!(active[2].hwnds, vec![9002]);
    assert_eq!(active[3].app_id, "unpinned.extra");
    assert!(active[3].is_running && active[3].first_seen_seq > 0);
}

#[test]
fn shared_parent_software_dirs_never_bind_unrelated_running_windows_to_pinned_slot() {
    let cases = [
        (
            r"D:\soft\aDrive\aDrive.exe",
            "aDrive",
            r"D:\soft\CC Switch\cc-switch.exe",
            "CC Switch",
        ),
        (
            r"D:\my_custom_dir\AppA\appa.exe",
            "AppA",
            r"D:\my_custom_dir\AppB\appb.exe",
            "AppB",
        ),
        (
            r"D:\常用软件\aDrive\aDrive.exe",
            "aDrive",
            r"D:\常用软件\CC Switch\cc-switch.exe",
            "CC Switch",
        ),
    ];

    for (idx, (pin_exe, pin_title, win_exe, win_title)) in cases.into_iter().enumerate() {
        let pin = PinnedShortcut {
            app_id: normalize_path_key(Path::new(pin_exe)),
            title: pin_title.into(),
            exe_path: Some(PathBuf::from(pin_exe)),
            launch_path: PathBuf::from(pin_exe),
            profile_directory: None,
        };
        let win = RunningWindowInfo {
            hwnd: 9500 + idx as isize,
            app_id: normalize_path_key(Path::new(win_exe)),
            window_aumid: None,
            process_aumid: None,
            title: win_title.into(),
            app_name: win_title.into(),
            exe_path: Some(PathBuf::from(win_exe)),
            profile_directory: None,
            is_minimized: false,
        };

        assert_eq!(
            pinned_match_score(&pin, &win),
            0,
            "{pin_exe} must not primary-match {win_exe}"
        );
        assert_eq!(
            best_pinned_match(std::slice::from_ref(&pin), &win),
            None,
            "{pin_exe} must not fallback-match {win_exe}"
        );

        let merged = merge_pinned_and_running(
            std::slice::from_ref(&pin),
            std::slice::from_ref(&win),
            win.hwnd,
            &HashSet::new(),
        );
        assert_eq!(merged.len(), 2, "{win_exe} must stay unpinned and separate from {pin_exe}");
        assert!(merged[0].is_pinned && !merged[0].is_running);
        assert!(!merged[1].is_pinned && merged[1].is_running && merged[1].hwnds == vec![win.hwnd]);
    }
}

#[test]
fn nested_app_executables_still_bind_to_pinned_slot_via_dedicated_install_root() {
    // 1. Discord pinned as `Update.exe` binds `D:\soft\Discord\app-1.0.9001\Discord.exe`.
    let pin_discord = PinnedShortcut {
        app_id: r"d:\soft\discord\update.exe".into(),
        title: "Discord".into(),
        exe_path: Some(PathBuf::from(r"D:\soft\Discord\Update.exe")),
        launch_path: PathBuf::from(r"D:\soft\Discord\Update.exe"),
        profile_directory: None,
    };
    let win_discord = RunningWindowInfo {
        hwnd: 9601,
        app_id: r"d:\soft\discord\app-1.0.9001\discord.exe".into(),
        window_aumid: None,
        process_aumid: None,
        title: "Discord".into(),
        app_name: "Discord".into(),
        exe_path: Some(PathBuf::from(r"D:\soft\Discord\app-1.0.9001\Discord.exe")),
        profile_directory: None,
        is_minimized: false,
    };
    assert_eq!(best_pinned_match(&[pin_discord], &win_discord), Some(0));

    // 2. Steam pinned under `D:\soft\Steam\steam.exe` binds `steamwebhelper.exe` under `bin\cef\...`.
    let pin_steam = PinnedShortcut {
        app_id: r"d:\soft\steam\steam.exe".into(),
        title: "Steam".into(),
        exe_path: Some(PathBuf::from(r"D:\soft\Steam\steam.exe")),
        launch_path: PathBuf::from(r"D:\soft\Steam\steam.exe"),
        profile_directory: None,
    };
    let win_steam_helper = RunningWindowInfo {
        hwnd: 9602,
        app_id: r"d:\soft\steam\bin\cef\cef.win7x64\steamwebhelper.exe".into(),
        window_aumid: None,
        process_aumid: None,
        title: "Steam".into(),
        app_name: "Steamwebhelper".into(),
        exe_path: Some(PathBuf::from(
            r"D:\soft\Steam\bin\cef\cef.win7x64\steamwebhelper.exe",
        )),
        profile_directory: None,
        is_minimized: false,
    };
    assert_eq!(best_pinned_match(&[pin_steam], &win_steam_helper), Some(0));

    // 3. Huorong pinned `HipsMain.exe` binds sibling `HipsTray.exe` inside `Huorong\Sysdiag\bin\`.
    let pin_huorong = PinnedShortcut {
        app_id: r"c:\program files\huorong\sysdiag\bin\hipsmain.exe".into(),
        title: "Huorong".into(),
        exe_path: Some(PathBuf::from(
            r"C:\Program Files\Huorong\Sysdiag\bin\HipsMain.exe",
        )),
        launch_path: PathBuf::from(r"C:\Program Files\Huorong\Sysdiag\bin\HipsMain.exe"),
        profile_directory: None,
    };
    let win_huorong_tray = RunningWindowInfo {
        hwnd: 9603,
        app_id: r"c:\program files\huorong\sysdiag\bin\hipstray.exe".into(),
        window_aumid: None,
        process_aumid: None,
        title: "火绒安全".into(),
        app_name: "HipsTray".into(),
        exe_path: Some(PathBuf::from(
            r"C:\Program Files\Huorong\Sysdiag\bin\HipsTray.exe",
        )),
        profile_directory: None,
        is_minimized: false,
    };
    assert_eq!(best_pinned_match(&[pin_huorong], &win_huorong_tray), Some(0));
}

