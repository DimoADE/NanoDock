use std::path::Path;

use super::*;

#[test]
fn startup_approved_binary_encoding_and_decoding_match_windows_spec() {
    assert_eq!(parse_startup_approved_enabled(&[]), None);
    for even in [0x00u8, 0x02, 0x06, 0xFE] {
        assert_eq!(parse_startup_approved_enabled(&[even, 0, 0, 0]), Some(true));
    }
    for odd in [0x01u8, 0x03, 0x07, 0xFF] {
        assert_eq!(parse_startup_approved_enabled(&[odd, 0, 0, 0]), Some(false));
    }

    let on = build_startup_approved_bytes(true);
    let off = build_startup_approved_bytes(false);
    assert_eq!(on.len(), 12);
    assert_eq!(off.len(), 12);
    assert_eq!(on[0], 0x02);
    assert_eq!(off[0], 0x03);
    assert_eq!(&on[1..], &[0u8; 11]);
    assert_eq!(&off[1..], &[0u8; 11]);
    assert_eq!(parse_startup_approved_enabled(&on), Some(true));
    assert_eq!(parse_startup_approved_enabled(&off), Some(false));
}

#[test]
fn extract_exe_path_handles_quoted_unquoted_extensions_and_edge_cases() {
    let cases = [
        (
            r#""C:\Program Files\My App\app.exe" --minimized"#,
            Some(r"C:\Program Files\My App\app.exe"),
        ),
        (
            r"C:\Tools\helper.exe /background",
            Some(r"C:\Tools\helper.exe"),
        ),
        (
            r"C:\Scripts\startup job.bat --quiet",
            Some(r"C:\Scripts\startup job.bat"),
        ),
        (
            r"C:\Scripts\run.CMD /c echo hi",
            Some(r"C:\Scripts\run.CMD"),
        ),
        (
            r"C:\Users\测试\我的应用.exe --arg",
            Some(r"C:\Users\测试\我的应用.exe"),
        ),
        (r"C:\Tools\plain_binary --flag", Some(r"C:\Tools\plain_binary")),
        (r#""""#, None),
        (r#""C:\unclosed\quote.exe"#, None),
        ("   \t  ", None),
    ];
    for (cmd, expected) in cases {
        assert_eq!(
            extract_exe_path_from_command(cmd).as_deref(),
            expected,
            "cmd={cmd}"
        );
    }
}

#[test]
fn is_startup_folder_file_filters_supported_extensions_case_insensitively() {
    for ok in ["app.lnk", "APP.LNK", "tool.exe", "run.BAT", "init.cmd"] {
        assert!(is_startup_folder_file(Path::new(ok)), "expected true for {ok}");
    }
    for skip in ["desktop.ini", "readme.txt", "no_ext", "archive.zip"] {
        assert!(!is_startup_folder_file(Path::new(skip)), "expected false for {skip}");
    }
}

#[test]
fn infer_publisher_matches_known_vendors_and_returns_empty_otherwise() {
    let cases = [
        ("OneDrive", None, "Microsoft Corporation"),
        ("Updater", Some(r"C:\Program Files\Google\Chrome\update.exe"), "Google LLC"),
        ("NanoDock", None, "NanoDock"),
        ("Steam", None, "Valve Corporation"),
        ("Discord", None, "Discord Inc."),
        ("WeChat", None, "Tencent"),
        ("NvContainer", Some(r"C:\NVIDIA\nv.exe"), "NVIDIA Corporation"),
        ("Graphics", Some(r"C:\Intel\igfx.exe"), "Intel Corporation"),
        ("RadeonSoftware", None, "AMD"),
        ("UnknownUtility", Some(r"C:\Custom\foo.exe"), ""),
    ];
    for (name, path, expected) in cases {
        assert_eq!(infer_publisher(name, path), expected, "name={name}");
    }
}

#[test]
fn set_startup_app_enabled_rejects_invalid_prefixes_and_empty_names() {
    assert!(set_startup_app_enabled("badprefix:app", true).is_err());
    assert!(set_startup_app_enabled("hkcu:   ", false).is_err());
    assert!(set_startup_app_enabled("folder:", true).is_err());
    assert!(set_startup_app_enabled("hklm:  ", true).is_err());
}
