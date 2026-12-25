use std::path::Path;

use shell_ui::UiLocale;

use super::client::{
    apply_sha256sums, build_download_agent_config, build_manifest_agent_config,
    is_allowed_release_host, sanitize_filename, sha256_file, validate_release_url,
};
use super::installer::{build_portable_update_script, detect_install_mode_from_exe};
use super::model::{
    AvailableUpdate, InstallMode, ReleaseManifest, SemVer, UpdateStatus, is_valid_sha256_hex,
    parse_github_release_api_json, parse_sha256sums,
};
use super::service::{
    PERIODIC_CHECK_INTERVAL_SECS, build_update_completed_toast_copy, build_update_toast_copy,
    evaluate_post_update_notice, nanodock_app_icon_rgba, should_auto_install_version,
    should_notify_for_version,
};

#[test]
fn semver_parsing_and_ordering_handle_v_prefix_and_prerelease() {
    let v016 = SemVer::parse("0.1.6").expect("0.1.6");
    let v017_tag = SemVer::parse("v0.1.7").expect("v0.1.7");
    let v017_rc = SemVer::parse("v0.1.7-rc.1").expect("v0.1.7-rc.1");
    let v017_beta = SemVer::parse("0.1.7-beta.2").expect("0.1.7-beta.2");
    let v100 = SemVer::parse("V1.0.0+build42").expect("1.0.0");

    assert!(v017_tag.is_newer_than(&v016));
    assert!(v017_tag.is_newer_than(&v017_rc));
    assert!(v017_rc.is_newer_than(&v017_beta));
    assert!(v017_beta.is_newer_than(&v016));
    assert!(v100.is_newer_than(&v017_tag));
    assert!(!v016.is_newer_than(&v016));

    assert!(SemVer::parse("").is_none());
    assert!(SemVer::parse("not-a-version").is_none());
    assert!(SemVer::parse("1.2.3.4").is_none());
}

#[test]
fn latest_json_manifest_and_install_mode_selection() {
    let sample_sha = "a".repeat(64);
    let portable_sha = "b".repeat(64);
    let raw = format!(
        r#"{{
          "schema_version": 1,
          "version": "0.1.7",
          "tag": "v0.1.7",
          "published_at": "2026-12-20T00:00:00Z",
          "release_url": "https://github.com/DimoADE/NanoDock/releases/tag/v0.1.7",
          "notes": "Auto-updater release",
          "installer": {{
            "filename": "NanoDock-v0.1.7-x64-Setup.exe",
            "latest_filename": "NanoDock-x64-Setup.exe",
            "url": "https://github.com/DimoADE/NanoDock/releases/download/v0.1.7/NanoDock-v0.1.7-x64-Setup.exe",
            "sha256": "{sample_sha}",
            "size_bytes": 12345678
          }},
          "portable": {{
            "filename": "NanoDock-v0.1.7-x64-portable.zip",
            "latest_filename": "NanoDock-x64-portable.zip",
            "url": "https://github.com/DimoADE/NanoDock/releases/download/v0.1.7/NanoDock-v0.1.7-x64-portable.zip",
            "sha256": "{portable_sha}",
            "size_bytes": 11345678
          }}
        }}"#
    );
    let manifest: ReleaseManifest = serde_json::from_str(&raw).expect("parse latest.json");
    let inst = AvailableUpdate::from_manifest(manifest.clone(), InstallMode::Installer);
    assert_eq!(inst.mode, InstallMode::Installer);
    assert!(inst.has_verified_package());
    assert_eq!(
        inst.asset.as_ref().map(|a| a.filename.as_str()),
        Some("NanoDock-v0.1.7-x64-Setup.exe")
    );

    let port = AvailableUpdate::from_manifest(manifest, InstallMode::Portable);
    assert_eq!(port.mode, InstallMode::Portable);
    assert!(port.has_verified_package());
    assert_eq!(
        port.asset.as_ref().map(|a| a.filename.as_str()),
        Some("NanoDock-v0.1.7-x64-portable.zip")
    );
}

#[test]
fn github_api_fallback_parses_assets_and_applies_sha256sums() {
    let api = r#"{
      "tag_name": "v0.1.8",
      "html_url": "https://github.com/DimoADE/NanoDock/releases/tag/v0.1.8",
      "published_at": "2026-12-21T10:00:00Z",
      "body": "Bug fixes",
      "draft": false,
      "prerelease": false,
      "assets": [
        {
          "name": "NanoDock-v0.1.8-x64-Setup.exe",
          "browser_download_url": "https://github.com/DimoADE/NanoDock/releases/download/v0.1.8/NanoDock-v0.1.8-x64-Setup.exe",
          "size": 15000000
        },
        {
          "name": "NanoDock-v0.1.8-x64-portable.zip",
          "browser_download_url": "https://github.com/DimoADE/NanoDock/releases/download/v0.1.8/NanoDock-v0.1.8-x64-portable.zip",
          "size": 14000000
        },
        {
          "name": "SHA256SUMS.txt",
          "browser_download_url": "https://github.com/DimoADE/NanoDock/releases/download/v0.1.8/SHA256SUMS.txt",
          "size": 300
        }
      ]
    }"#;

    let (mut manifest, sums_url) = parse_github_release_api_json(api).expect("parse api json");
    assert_eq!(manifest.version, "0.1.8");
    assert!(sums_url.is_some());

    let h_setup = "1".repeat(64);
    let h_zip = "2".repeat(64);
    let sums_text = format!(
        "{h_setup}  NanoDock-v0.1.8-x64-Setup.exe\n{h_zip}  *NanoDock-v0.1.8-x64-portable.zip\n"
    );
    let parsed = parse_sha256sums(&sums_text);
    assert_eq!(parsed.len(), 2);
    apply_sha256sums(&mut manifest, &parsed);
    assert_eq!(manifest.installer.as_ref().unwrap().sha256, h_setup);
    assert_eq!(manifest.portable.as_ref().unwrap().sha256, h_zip);
}

#[test]
fn url_allowlist_and_filename_sanitizer_block_unsafe_inputs() {
    assert!(is_allowed_release_host("github.com"));
    assert!(is_allowed_release_host("objects.githubusercontent.com"));
    assert!(!is_allowed_release_host("evil.example.com"));
    assert!(!is_allowed_release_host("github.com.evil.test"));

    assert!(validate_release_url("http://github.com/DimoADE/NanoDock").is_err());
    assert!(validate_release_url("https://127.0.0.1/latest.json").is_err());
    assert!(validate_release_url("https://evil.example.com/setup.exe").is_err());

    assert_eq!(
        sanitize_filename("NanoDock-v0.1.7-x64-Setup.exe").unwrap(),
        "NanoDock-v0.1.7-x64-Setup.exe"
    );
    assert!(sanitize_filename("../evil.exe").is_err());
    assert!(sanitize_filename(r"a\b.exe").is_err());
    assert!(sanitize_filename("C:\\evil.exe").is_err());
}

#[test]
fn sha256_file_matches_known_vector_and_validates_hex() {
    let dir = std::env::temp_dir().join(format!(
        "nanodock-updater-test-{}",
        std::process::id()
    ));
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("vector.bin");
    std::fs::write(&path, b"abc").expect("write test vector");

    let digest = sha256_file(&path).expect("hash file");
    assert_eq!(
        digest,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert!(is_valid_sha256_hex(&digest));
    assert!(!is_valid_sha256_hex("short"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn skip_version_and_reminder_deduplication_rules() {
    assert_eq!(PERIODIC_CHECK_INTERVAL_SECS, 3600);
    assert!(should_notify_for_version("0.1.7", "", None, false));
    assert!(!should_notify_for_version("0.1.7", "0.1.7", None, false));
    assert!(!should_notify_for_version("0.1.7", "v0.1.7", None, false));
    assert!(!should_notify_for_version("0.1.7", "", Some("0.1.7"), false));
    assert!(should_notify_for_version("0.1.8", "0.1.7", Some("0.1.7"), false));
    assert!(!should_notify_for_version("0.1.8", "", None, true));

    // Silent auto-install gating ("下次自动更新，不再提醒").
    assert!(should_auto_install_version("0.2.0", "", true, true, None, false));
    assert!(!should_auto_install_version("0.2.0", "", false, true, None, false));
    assert!(!should_auto_install_version("0.2.0", "", true, false, None, false));
    assert!(!should_auto_install_version("0.2.0", "0.2.0", true, true, None, false));
    assert!(!should_auto_install_version("0.2.0", "", true, true, Some("0.2.0"), false));
    assert!(!should_auto_install_version("0.2.0", "", true, true, None, true));
}

#[test]
fn post_update_completion_notice_handles_fresh_upgrade_and_pending_states() {
    // Fresh install: persist current version silently without showing toast.
    assert_eq!(evaluate_post_update_notice("0.1.6", "", ""), (false, true));
    // Same version on normal restart: no toast, no unnecessary write.
    assert_eq!(evaluate_post_update_notice("0.1.6", "0.1.6", ""), (false, false));
    // Upgraded after installer relaunch with pending target: show completion toast & persist.
    assert_eq!(evaluate_post_update_notice("0.2.0", "0.1.6", "0.2.0"), (true, true));
    // Upgraded without pending marker (e.g. manual Setup.exe): show completion toast & persist.
    assert_eq!(evaluate_post_update_notice("0.2.0", "0.1.6", ""), (true, true));
    // Pending target not reached yet (user aborted installer): stay quiet.
    assert_eq!(evaluate_post_update_notice("0.1.6", "0.1.6", "0.2.0"), (false, false));
}

#[test]
fn install_mode_detection_and_portable_script_escaping() {
    let dir = std::env::temp_dir().join(format!(
        "nanodock-mode-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let exe = dir.join("NanoDock.exe");
    std::fs::write(&exe, b"").expect("exe");
    assert_eq!(detect_install_mode_from_exe(&exe), InstallMode::Portable);

    std::fs::write(dir.join("unins000.exe"), b"").expect("unins");
    assert_eq!(detect_install_mode_from_exe(&exe), InstallMode::Installer);
    let _ = std::fs::remove_dir_all(&dir);

    let script = build_portable_update_script(
        4242,
        Path::new(r"C:\Users\O'Reilly\updates\NanoDock.zip"),
        Path::new(r"C:\Apps\NanoDock"),
        Path::new(r"C:\Apps\NanoDock\NanoDock.exe"),
        Path::new(r"C:\Users\O'Reilly\updates\apply.ps1"),
    );
    assert!(script.contains("$pidToWait = 4242"));
    assert!(script.contains("O''Reilly"));
    assert!(script.contains("Expand-Archive"));
    assert!(script.contains("if (-not $exited"));
    assert!(script.contains("NanoDock-update-stage-"));
    assert!(script.contains("NanoDock-update-backup-"));
}

#[cfg(windows)]
#[test]
fn p1_07_portable_update_script_aborts_on_running_pid_timeout_and_preserves_install_on_bad_zip() {
    use std::process::Command;

    use super::installer::build_portable_update_script_with_wait;

    let root = std::env::temp_dir().join(format!(
        "nanodock-p1-07-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let install_dir = root.join("install");
    std::fs::create_dir_all(&install_dir).unwrap();
    let exe_path = install_dir.join("NanoDock.exe");
    std::fs::write(&exe_path, b"old-working-binary").unwrap();
    let bad_zip = root.join("corrupt.zip");
    std::fs::write(&bad_zip, b"not-a-valid-zip-archive").unwrap();

    // 1. Live PID timeout -> must exit non-zero and leave install directory completely untouched.
    let script_timeout = root.join("apply-timeout.ps1");
    let content = build_portable_update_script_with_wait(
        std::process::id(),
        &bad_zip,
        &install_dir,
        &exe_path,
        &script_timeout,
        2,
        20,
    );
    std::fs::write(&script_timeout, content).unwrap();
    let status = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&script_timeout)
        .status()
        .expect("run timeout portable script");
    assert!(!status.success(), "script must fail when parent process never exits");
    assert_eq!(std::fs::read(&exe_path).unwrap(), b"old-working-binary");
    let log_text = std::fs::read_to_string(script_timeout.with_extension("log")).unwrap_or_default();
    assert!(log_text.contains("Timed out waiting for pid"), "expected timeout log: {log_text}");

    // 2. Non-existent PID with corrupt zip -> staged expand fails and preserves existing install.
    let script_corrupt = root.join("apply-corrupt.ps1");
    let content2 = build_portable_update_script_with_wait(
        999_999_999,
        &bad_zip,
        &install_dir,
        &exe_path,
        &script_corrupt,
        1,
        10,
    );
    std::fs::write(&script_corrupt, content2).unwrap();
    let status2 = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&script_corrupt)
        .status()
        .expect("run corrupt zip portable script");
    assert!(!status2.success(), "corrupt zip must fail update");
    assert_eq!(std::fs::read(&exe_path).unwrap(), b"old-working-binary");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn update_status_and_toast_copy_cover_all_four_locales_cleanly() {
    let avail = AvailableUpdate {
        version: "0.2.0".into(),
        tag: "v0.2.0".into(),
        published_at: String::new(),
        release_url: "https://github.com/DimoADE/NanoDock/releases/tag/v0.2.0".into(),
        notes: String::new(),
        mode: InstallMode::Installer,
        asset: None,
    };
    let statuses = [
        UpdateStatus::Idle,
        UpdateStatus::Checking,
        UpdateStatus::UpToDate {
            checked_version: "0.1.6".into(),
        },
        UpdateStatus::Available(avail.clone()),
        UpdateStatus::Downloading {
            update: avail.clone(),
            percent: 42,
        },
        UpdateStatus::Verifying {
            update: avail.clone(),
        },
        UpdateStatus::Error {
            message: "network timeout".into(),
            last_available: None,
        },
    ];
    for &locale in UiLocale::ALL {
        let (title, body) = build_update_toast_copy(locale, "v0.2.0");
        assert!(!title.is_empty() && !body.is_empty());
        let (done_title, done_body) = build_update_completed_toast_copy(locale, "0.2.0");
        assert!(!done_title.is_empty() && !done_body.is_empty());
        for st in &statuses {
            let text = st.summary_text(locale);
            assert!(!text.is_empty());
            assert!(!text.contains("DIP"));
            assert!(!text.contains("::"));
        }
    }
    assert_eq!(
        build_update_completed_toast_copy(UiLocale::ZhCn, "0.2.0").0,
        "NanoDock已更新至v0.2.0"
    );
    let brand_icon = nanodock_app_icon_rgba().expect("official NanoDock PNG icon must decode");
    assert_eq!((brand_icon.width, brand_icon.height), (96, 96));
}

#[test]
fn updater_http_configs_explicitly_select_native_tls_and_https_only() {
    for cfg in [build_manifest_agent_config(), build_download_agent_config()] {
        assert!(cfg.https_only(), "updater client must enforce HTTPS-only");
        assert_eq!(
            cfg.max_redirects(),
            0,
            "updater must disable automatic redirects and re-validate every hop"
        );
        assert_eq!(
            cfg.tls_config().provider(),
            ureq::tls::TlsProvider::NativeTls,
            "ureq 3.x defaults to Rustls (unenabled feature) and panics on HTTPS unless NativeTls is explicit"
        );
    }
}

#[test]
fn updater_release_url_and_ipv4_mapped_ssrf_guards_hold() {
    assert_eq!(
        super::service::sanitize_github_release_url(
            "https://github.com/DimoADE/NanoDock/releases/tag/v0.3.0"
        ),
        "https://github.com/DimoADE/NanoDock/releases/tag/v0.3.0"
    );
    assert_eq!(
        super::service::sanitize_github_release_url("https://evil.example.com/phish"),
        super::model::RELEASES_PAGE_URL
    );
    assert_eq!(
        super::service::sanitize_github_release_url("file:///C:/Windows/System32/cmd.exe"),
        super::model::RELEASES_PAGE_URL
    );
    assert!(validate_release_url("https://[::ffff:127.0.0.1]/release.zip").is_err());
    assert!(validate_release_url("http://github.com/DimoADE/NanoDock").is_err());
}
