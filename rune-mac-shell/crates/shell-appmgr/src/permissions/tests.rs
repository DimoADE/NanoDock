use std::fs;
use std::path::{Path, PathBuf};

use crate::model::{AppMgrError, AppRecord, PrivacyAccessState, PrivacyCapability};
use crate::permissions::appx_manifest::{
    parse_appx_manifest_capabilities, read_manifest_capabilities,
};
use crate::permissions::consent_store::{
    decode_non_packaged_key, evaluate_consent_state, filetime_100ns_to_unix_secs,
    privacy_settings_uri, set_uwp_privacy_consent,
};
use crate::permissions::firewall::{
    FIREWALL_RULE_PREFIX, build_firewall_rule_name, is_elevation_error_text,
    parse_netsh_outbound_block_rules, set_app_firewall_block,
};

#[test]
fn filetime_conversion_handles_zero_pre_epoch_and_known_timestamps() {
    assert_eq!(filetime_100ns_to_unix_secs(0), None);
    // 1969-12-31T23:59:59Z is 1 second before Unix epoch.
    let pre_epoch = (11_644_473_600u64 - 1) * 10_000_000;
    assert_eq!(filetime_100ns_to_unix_secs(pre_epoch), None);

    // Exact Unix epoch (1970-01-01T00:00:00Z).
    let unix_epoch = 11_644_473_600u64 * 10_000_000;
    assert_eq!(filetime_100ns_to_unix_secs(unix_epoch), Some(0));

    // 2025-01-01T00:00:00Z = 1_735_689_600 Unix seconds.
    let unix_2025 = 1_735_689_600u64;
    let ft_2025 = (11_644_473_600u64 + unix_2025) * 10_000_000 + 9_999_999;
    assert_eq!(filetime_100ns_to_unix_secs(ft_2025), Some(unix_2025));
}

#[test]
fn decode_non_packaged_key_restores_windows_path() {
    assert_eq!(
        decode_non_packaged_key("C:#Program Files#Google#Chrome#Application#chrome.exe"),
        r"C:\Program Files\Google\Chrome\Application\chrome.exe"
    );
    assert_eq!(
        decode_non_packaged_key("D:#Apps#OBS Studio#bin#64bit#obs64.exe"),
        r"D:\Apps\OBS Studio\bin\64bit\obs64.exe"
    );
}

#[test]
fn evaluate_consent_state_detects_live_in_use_and_static_states() {
    let ft_active = (11_644_473_600u64 + 1_700_000_000) * 10_000_000;
    let ft_stop = (11_644_473_600u64 + 1_700_000_120) * 10_000_000;

    // start > 0 && stop == 0 => live InUse even if Value is Allow or absent.
    let (state, ts, live) = evaluate_consent_state(Some("Allow"), ft_active, 0);
    assert_eq!(state, PrivacyAccessState::InUse);
    assert_eq!(ts, Some(1_700_000_000));
    assert!(live);

    // start > 0 && stop > 0 => not live; honors Allow / Deny.
    let (state, ts, live) = evaluate_consent_state(Some("Allow"), ft_active, ft_stop);
    assert_eq!(state, PrivacyAccessState::Allowed);
    assert_eq!(ts, Some(1_700_000_000));
    assert!(!live);

    let (state, ts, live) = evaluate_consent_state(Some("Deny"), ft_active, ft_stop);
    assert_eq!(state, PrivacyAccessState::Denied);
    assert_eq!(ts, Some(1_700_000_000));
    assert!(!live);

    let (state, ts, live) = evaluate_consent_state(None, 0, 0);
    assert_eq!(state, PrivacyAccessState::Unknown);
    assert_eq!(ts, None);
    assert!(!live);
}

#[test]
fn desktop_consent_toggle_returns_settings_uri_guidance() {
    let err = set_uwp_privacy_consent(
        "C:#Program Files#Demo#demo.exe",
        PrivacyCapability::Microphone,
        false,
    )
    .expect_err("desktop NonPackaged app must not allow direct registry toggle");

    match err {
        AppMgrError::InvalidInput(msg) => {
            assert!(
                msg.contains(privacy_settings_uri(PrivacyCapability::Microphone)),
                "expected ms-settings URI in message, got: {msg}"
            );
        }
        other => panic!("expected InvalidInput, got {other:?}"),
    }

    assert!(set_uwp_privacy_consent("NonPackaged", PrivacyCapability::Webcam, true).is_err());
    assert!(set_uwp_privacy_consent(r"..\Evil", PrivacyCapability::Location, true).is_err());
}

#[cfg(windows)]
#[test]
fn consent_store_isolated_hkcu_round_trip() {
    use crate::permissions::consent_store::{
        query_privacy_entries_under, set_uwp_privacy_consent_under,
    };
    use windows_registry::CURRENT_USER;

    struct Guard(String);
    impl Drop for Guard {
        fn drop(&mut self) {
            let _ = CURRENT_USER.remove_tree(&self.0);
        }
    }

    let base = format!(
        r"Software\RuneMacShellTest\appmgr_consent_{}",
        std::process::id()
    );
    let _ = CURRENT_USER.remove_tree(&base);
    let _guard = Guard(base.clone());

    let pfn = "Contoso.CameraApp_8wekyb3d8bbwe";
    set_uwp_privacy_consent_under(CURRENT_USER, &base, pfn, PrivacyCapability::Webcam, true)
        .expect("set uwp webcam Allow");

    let np_key = CURRENT_USER
        .create(format!(
            r"{base}\microphone\NonPackaged\C:#Program Files#VoiceApp#voice.exe"
        ))
        .expect("create non-packaged microphone entry");
    let live_start = (11_644_473_600u64 + 1_740_000_000) * 10_000_000;
    np_key.set_string("Value", "Allow").unwrap();
    np_key.set_u64("LastUsedTimeStart", live_start).unwrap();
    np_key.set_u64("LastUsedTimeStop", 0).unwrap();

    let apps = vec![
        AppRecord {
            id: "uwp-cam".into(),
            name: "Contoso Camera".into(),
            package_family_name: Some(pfn.into()),
            ..Default::default()
        },
        AppRecord {
            id: "win32-voice".into(),
            name: "Voice Studio".into(),
            executable_path: Some(PathBuf::from(r"C:\Program Files\VoiceApp\voice.exe")),
            ..Default::default()
        },
    ];

    let entries = query_privacy_entries_under(CURRENT_USER, &base, &apps);
    assert_eq!(entries.len(), 2);

    // Live entry must be sorted first.
    assert_eq!(entries[0].app_id.as_deref(), Some("win32-voice"));
    assert_eq!(entries[0].app_name, "Voice Studio");
    assert_eq!(entries[0].capability, PrivacyCapability::Microphone);
    assert_eq!(entries[0].state, PrivacyAccessState::InUse);
    assert!(entries[0].is_live);
    assert!(!entries[0].can_toggle_directly);

    assert_eq!(entries[1].app_id.as_deref(), Some("uwp-cam"));
    assert_eq!(entries[1].capability, PrivacyCapability::Webcam);
    assert_eq!(entries[1].state, PrivacyAccessState::Allowed);
    assert!(entries[1].can_toggle_directly);

    // Toggle UWP to Deny and verify update.
    set_uwp_privacy_consent_under(CURRENT_USER, &base, pfn, PrivacyCapability::Webcam, false)
        .expect("set uwp webcam Deny");
    let updated = query_privacy_entries_under(CURRENT_USER, &base, &apps);
    let cam = updated
        .iter()
        .find(|e| e.app_id.as_deref() == Some("uwp-cam"))
        .expect("uwp-cam entry");
    assert_eq!(cam.state, PrivacyAccessState::Denied);
}

#[test]
fn parse_appx_manifest_extracts_capabilities_across_namespaces_and_dedups() {
    let xml = r#"
    <?xml version="1.0" encoding="utf-8"?>
    <Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10"
             xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10"
             xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities">
      <!-- <DeviceCapability Name="location" /> commented out must be ignored -->
      <Applications>
        <Application Id="App">
          <Extensions>
            <Extension Category="windows.backgroundTasks" EntryPoint="Bg.Task" />
          </Extensions>
        </Application>
      </Applications>
      <Capabilities>
        <Capability Name="internetClient" />
        <uap:Capability Name="documentsLibrary" />
        <uap:Capability Name='contacts' />
        <rescap:Capability Name="broadFileSystemAccess" />
        <DeviceCapability Name="webcam" />
        <DeviceCapability
            Name="microphone" />
        <DeviceCapability Name="webcam" />
      </Capabilities>
    </Package>
    "#;

    let caps = parse_appx_manifest_capabilities(xml);
    assert_eq!(
        caps,
        vec![
            PrivacyCapability::BackgroundApps,
            PrivacyCapability::Documents,
            PrivacyCapability::Contacts,
            PrivacyCapability::FileSystem,
            PrivacyCapability::Webcam,
            PrivacyCapability::Microphone,
        ]
    );

    // Verify reading from a real temp directory.
    let dir = std::env::temp_dir().join(format!("appmgr-manifest-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("AppxManifest.xml"), xml).unwrap();
    assert_eq!(read_manifest_capabilities(&dir), caps);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn firewall_rule_name_sanitizes_and_hashes_deterministically() {
    let exe_a = Path::new(r"C:\Program Files\My App\bin\app.exe");
    let exe_b = Path::new(r"D:\Portable\My App\app.exe");

    let rule_a = build_firewall_rule_name("My App / v2; \"drop\" & <bad>", exe_a);
    let rule_a2 = build_firewall_rule_name("My App / v2; \"drop\" & <bad>", exe_a);
    let rule_b = build_firewall_rule_name("My App / v2; \"drop\" & <bad>", exe_b);

    assert_eq!(rule_a, rule_a2);
    assert_ne!(rule_a, rule_b);
    assert!(rule_a.starts_with(FIREWALL_RULE_PREFIX));
    assert!(!rule_a.contains('"'));
    assert!(!rule_a.contains(';'));
    assert!(!rule_a.contains('&'));
    assert!(!rule_a.contains('<'));
    assert!(!rule_a.contains('>'));
    assert!(rule_a.ends_with(')'));

    // Empty app_id falls back to exe file stem.
    let fallback = build_firewall_rule_name("   ", exe_a);
    assert!(fallback.starts_with("NanoAppManager Block - app ("));
}

#[test]
fn firewall_parses_english_and_chinese_netsh_output_and_elevation_errors() {
    let sample = r#"
Rule Name:                            Other Rule
----------------------------------------------------------------------
Enabled:                              Yes
Direction:                            Out
Program:                              C:\other.exe
Action:                               Block

Rule Name:                            NanoAppManager Block - Foo (1234abcd)
----------------------------------------------------------------------
Enabled:                              Yes
Direction:                            Out
Program:                              C:\Program Files\Foo\foo.exe
Action:                               Block

规则名称:                             NanoAppManager Block - Bar (deadbeef)
----------------------------------------------------------------------
已启用:                               是
方向:                                 出站
程序:                                 D:\Tools\Bar\bar.exe
操作:                                 阻止

Rule Name:                            NanoAppManager Block - Disabled (00001111)
----------------------------------------------------------------------
Enabled:                              No
Direction:                            Out
Program:                              C:\disabled.exe
Action:                               Block
"#;

    let parsed = parse_netsh_outbound_block_rules(sample);
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].0, "NanoAppManager Block - Foo (1234abcd)");
    assert_eq!(parsed[0].1, PathBuf::from(r"C:\Program Files\Foo\foo.exe"));
    assert_eq!(parsed[1].0, "NanoAppManager Block - Bar (deadbeef)");
    assert_eq!(parsed[1].1, PathBuf::from(r"D:\Tools\Bar\bar.exe"));

    assert!(is_elevation_error_text(
        "The requested operation requires elevation (Run as administrator).",
        "the requested operation requires elevation (run as administrator)."
    ));
    assert!(is_elevation_error_text("请求的操作需要提升(作为管理员运行)。", ""));

    // Rejects invalid executable paths containing quotes or control characters.
    assert!(matches!(
        set_app_firewall_block("app", Path::new("C:\\bad\"path\\a.exe"), true),
        Err(AppMgrError::InvalidInput(_))
    ));
}

#[test]
fn run_as_admin_layers_flag_codec_preserves_other_compat_tokens() {
    use super::run_as_admin::{layers_value_has_run_as_admin, update_layers_value};

    assert!(!layers_value_has_run_as_admin(""));
    assert!(!layers_value_has_run_as_admin("~ HIGHDPIAWARE"));
    assert!(layers_value_has_run_as_admin("~ RUNASADMIN"));
    assert!(layers_value_has_run_as_admin("~ HIGHDPIAWARE runasadmin"));

    assert_eq!(update_layers_value(None, true).as_deref(), Some("~ RUNASADMIN"));
    assert_eq!(
        update_layers_value(Some("~ HIGHDPIAWARE"), true).as_deref(),
        Some("~ HIGHDPIAWARE RUNASADMIN")
    );
    assert_eq!(
        update_layers_value(Some("~ HIGHDPIAWARE RUNASADMIN"), false).as_deref(),
        Some("~ HIGHDPIAWARE")
    );
    assert_eq!(update_layers_value(Some("~ RUNASADMIN"), false), None);
}
