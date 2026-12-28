#[test]
fn internal_get_window_text_reads_live_caption_without_sendmessage_hang() {
    let hinst = unsafe { GetModuleHandleW(None).unwrap_or_default() };
    let titled = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("STATIC"),
            w!("RuneNonBlockingCaptionTest"),
            WS_POPUP,
            -32000,
            -32000,
            16,
            16,
            None,
            None,
            Some(hinst.into()),
            None,
        )
        .expect("CreateWindowExW titled dummy")
    };
    let empty = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("STATIC"),
            w!(""),
            WS_POPUP,
            -32000,
            -32000,
            16,
            16,
            None,
            None,
            Some(hinst.into()),
            None,
        )
        .expect("CreateWindowExW empty dummy")
    };

    assert_eq!(
        read_window_title_nonblocking(titled),
        "RuneNonBlockingCaptionTest"
    );
    assert!(has_window_title_nonblocking(titled));
    assert_eq!(read_window_title_nonblocking(empty), "");
    assert!(!has_window_title_nonblocking(empty));
    assert!(!is_manageable_foreground_window(titled.0 as isize));

    unsafe {
        let _ = DestroyWindow(titled);
        let _ = DestroyWindow(empty);
    }
}

#[test]
fn extract_app_install_dirs_isolates_sibling_apps_under_shared_parent_dirs() {
    // Issue #24: D:\soft shared container must never be extracted as an app install root.
    let adrive_soft = extract_app_install_dirs(r"D:\soft\aDrive\aDrive.exe");
    let cc_soft = extract_app_install_dirs(r"D:\soft\CC Switch\cc-switch.exe");
    assert_eq!(adrive_soft, vec![r"d:\soft\adrive"]);
    assert_eq!(cc_soft, vec![r"d:\soft\cc switch"]);
    assert!(adrive_soft.iter().all(|d| !cc_soft.contains(d)));

    // Arbitrary custom English parent folder must never leak into extracted install dirs.
    let app_a = extract_app_install_dirs(r"D:\my_custom_dir\AppA\appa.exe");
    let app_b = extract_app_install_dirs(r"D:\my_custom_dir\AppB\appb.exe");
    assert_eq!(app_a, vec![r"d:\my_custom_dir\appa"]);
    assert_eq!(app_b, vec![r"d:\my_custom_dir\appb"]);
    assert!(app_a.iter().all(|d| !app_b.contains(d)));

    // Arbitrary custom Chinese parent folder (and localized app folder names).
    let adrive_cn = extract_app_install_dirs(r"D:\常用软件\aDrive\aDrive.exe");
    let cc_cn = extract_app_install_dirs(r"D:\常用软件\CC Switch\cc-switch.exe");
    let adrive_cn_app = extract_app_install_dirs(r"D:\常用软件\阿里云盘\aDrive.exe");
    assert_eq!(adrive_cn, vec![r"d:\常用软件\adrive"]);
    assert_eq!(cc_cn, vec![r"d:\常用软件\cc switch"]);
    assert_eq!(adrive_cn_app, vec![r"d:\常用软件\阿里云盘"]);
    assert!(adrive_cn.iter().all(|d| !cc_cn.contains(d)));
    assert!(adrive_cn_app.iter().all(|d| !cc_cn.contains(d)));

    // Executables placed directly inside generic containers, drive roots, or user home folders.
    assert!(extract_app_install_dirs(r"D:\aDrive.exe").is_empty());
    assert!(extract_app_install_dirs(r"D:\soft\tool.exe").is_empty());
    assert!(extract_app_install_dirs(r"C:\Users\alice\Desktop\tool.exe").is_empty());
    assert!(extract_app_install_dirs(r"C:\Users\alice\Downloads\tool.exe").is_empty());
    assert!(extract_app_install_dirs(r"C:\Users\alice\bin\tool.exe").is_empty());

    // App folder names starting with `v<digit>` or digits without dots must NOT be mistaken for
    // version subdirectories (`v2rayN`, `360`).
    assert_eq!(
        extract_app_install_dirs(r"D:\my_custom_dir\v2rayN\v2rayN.exe"),
        vec![r"d:\my_custom_dir\v2rayn"]
    );
    assert_eq!(
        extract_app_install_dirs(r"D:\my_custom_dir\360\360se.exe"),
        vec![r"d:\my_custom_dir\360"]
    );
}

#[test]
fn extract_app_install_dirs_ascends_through_legitimate_nested_app_subdirs() {
    // Squirrel app under `D:\soft\Discord`: ascends from `app-1.0.9001` to `Discord`, stops before `soft`.
    let discord_app = extract_app_install_dirs(r"D:\soft\Discord\app-1.0.9001\Discord.exe");
    let discord_upd = extract_app_install_dirs(r"D:\soft\Discord\Update.exe");
    assert!(discord_app.contains(&r"d:\soft\discord".to_string()));
    assert!(!discord_app.contains(&r"d:\soft".to_string()));
    assert_eq!(discord_upd, vec![r"d:\soft\discord"]);

    // Deeply nested Steam CEF helper ascends through `cef.win7x64 -> cef -> bin -> Steam` and stops.
    let steam_helper =
        extract_app_install_dirs(r"D:\soft\Steam\bin\cef\cef.win7x64\steamwebhelper.exe");
    let steam_main = extract_app_install_dirs(r"D:\soft\Steam\steam.exe");
    assert!(steam_helper.contains(&r"d:\soft\steam".to_string()));
    assert!(!steam_helper.contains(&r"d:\soft".to_string()));
    assert_eq!(steam_main, vec![r"d:\soft\steam"]);

    // Huorong `Sysdiag\bin\HipsMain.exe` ascends through `bin -> Sysdiag -> Huorong`.
    let huorong = extract_app_install_dirs(r"C:\Program Files\Huorong\Sysdiag\bin\HipsMain.exe");
    assert!(huorong.contains(&r"c:\program files\huorong\sysdiag".to_string()));
    assert!(huorong.contains(&r"c:\program files\huorong".to_string()));
    assert!(!huorong.contains(&r"c:\program files".to_string()));

    // Versioned Weixin (`4.0.1.21`), `v2.3.1`, and LGHUB subdirectories ascend cleanly.
    let weixin_ver = extract_app_install_dirs(r"D:\Program Files\Tencent\Weixin\4.0.1.21\Weixin.exe");
    assert!(weixin_ver.contains(&r"d:\program files\tencent\weixin".to_string()));
    assert!(!weixin_ver.contains(&r"d:\program files\tencent".to_string()));

    let v_ver = extract_app_install_dirs(r"D:\my_custom_dir\MyTool\v2.3.1\MyTool.exe");
    assert!(v_ver.contains(&r"d:\my_custom_dir\mytool".to_string()));
    assert!(!v_ver.contains(&r"d:\my_custom_dir".to_string()));

    let lghub_agent = extract_app_install_dirs(r"C:\Program Files\LGHUB\agent\lghub_agent.exe");
    assert!(lghub_agent.contains(&r"c:\program files\lghub".to_string()));
    assert!(!lghub_agent.contains(&r"c:\program files".to_string()));
}

