//! Integration tests for Windows DPAPI password vault and isolated Per-User file associations.

use std::fs;
use std::path::{Path, PathBuf};

use shell_archive::crypto::DpapiPasswordVault;
use shell_archive::model::ArchiveError;
use shell_archive::win_assoc::{
    REGISTERED_APP_NAME, SUPPORTED_ASSOC_EXTENSIONS, all_progid_names, lookup_ext_info,
    normalize_extension,
};

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("{prefix}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp test dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn contains_subslice(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn dpapi_vault_add_load_remove_clear_and_no_plaintext_on_disk() {
    let dir = TempDirGuard::new("NanoDockVaultTest");
    let vault_file = dir.path().join("archive-keyring.bin");
    let vault = DpapiPasswordVault::with_path(vault_file.clone());

    assert!(vault.load().expect("empty load").is_empty());
    assert!(vault.auto_try_secrets().is_empty());

    let secret_a = "SuperSecret!Pass#2026";
    let label_a = "ReleaseBackupVaultLabel";
    let secret_b = "AnotherUniqueSecret_99";
    let label_b = "工作归档密码";

    let entry_a = vault
        .add_password(label_a.to_string(), secret_a.to_string())
        .expect("add first password");
    let entry_b = vault
        .add_password(label_b.to_string(), secret_b.to_string())
        .expect("add second password");
    let entry_dup = vault
        .add_password("DuplicateSecretLabel".to_string(), secret_a.to_string())
        .expect("add duplicate secret");

    assert_ne!(entry_a.id, entry_b.id);
    assert_ne!(entry_b.id, entry_dup.id);

    // Verify raw file bytes on disk NEVER contain plaintext secrets or labels.
    let raw = fs::read(&vault_file).expect("read raw encrypted vault file");
    assert!(
        raw.starts_with(b"NDVAULT1"),
        "expected vault magic header prefix"
    );
    assert!(
        !contains_subslice(&raw, secret_a.as_bytes()),
        "raw vault file must never contain plaintext secret_a"
    );
    assert!(
        !contains_subslice(&raw, secret_b.as_bytes()),
        "raw vault file must never contain plaintext secret_b"
    );
    assert!(
        !contains_subslice(&raw, label_a.as_bytes()),
        "raw vault file must never contain plaintext label_a"
    );
    assert!(
        !contains_subslice(&raw, label_b.as_bytes()),
        "raw vault file must never contain plaintext label_b"
    );

    // Verify decryption round-trip.
    let loaded = vault.load().expect("load encrypted vault");
    assert_eq!(loaded, vec![entry_a.clone(), entry_b.clone(), entry_dup.clone()]);

    // Verify deduplicated secrets preserve insertion order.
    assert_eq!(
        vault.auto_try_secrets(),
        vec![secret_a.to_string(), secret_b.to_string()]
    );

    // Verify removal of existing and non-existent ids.
    assert!(
        vault
            .remove_password(&entry_b.id)
            .expect("remove existing entry")
    );
    assert!(
        !vault
            .remove_password("non-existent-id")
            .expect("remove missing entry")
    );
    let after_remove = vault.load().expect("load after remove");
    assert_eq!(after_remove, vec![entry_a, entry_dup]);

    // Verify clear removes file and is idempotent.
    vault.clear().expect("clear vault");
    assert!(!vault_file.exists());
    assert!(vault.load().expect("load after clear").is_empty());
    vault.clear().expect("second clear is idempotent");
}

#[test]
fn dpapi_vault_rejects_empty_secret_and_corrupt_header() {
    let dir = TempDirGuard::new("NanoDockVaultErrorTest");
    let vault_file = dir.path().join("archive-keyring.bin");
    let vault = DpapiPasswordVault::with_path(vault_file.clone());

    assert!(vault.add_password("Empty".to_string(), String::new()).is_err());

    fs::write(&vault_file, b"NOT_A_VALID_VAULT").expect("write corrupt header");
    let err = vault.load().expect_err("corrupt header must fail");
    assert!(matches!(err, ArchiveError::CorruptArchive(_)));
}

#[test]
fn supported_extension_catalog_matches_expected_progids_and_icons() {
    assert_eq!(SUPPORTED_ASSOC_EXTENSIONS.len(), 14);
    assert_eq!(all_progid_names().len(), 10);
    assert_eq!(normalize_extension(" ZIP "), ".zip");
    assert_eq!(normalize_extension(".7Z"), ".7z");

    assert_eq!(lookup_ext_info("zip").unwrap().prog_id, "NanoDock.Archive.zip");
    assert_eq!(lookup_ext_info(".zip").unwrap().icon_file, "archive-zip.ico");
    assert_eq!(lookup_ext_info(".7z").unwrap().icon_file, "archive-7z.ico");
    assert_eq!(lookup_ext_info(".rar").unwrap().icon_file, "archive-rar.ico");
    assert_eq!(lookup_ext_info(".tar").unwrap().icon_file, "archive-tar.ico");
    assert_eq!(lookup_ext_info(".tgz").unwrap().prog_id, "NanoDock.Archive.gz");
    assert_eq!(lookup_ext_info(".txz").unwrap().prog_id, "NanoDock.Archive.xz");
    assert_eq!(lookup_ext_info(".tzst").unwrap().prog_id, "NanoDock.Archive.zst");
    assert_eq!(lookup_ext_info(".tbz2").unwrap().prog_id, "NanoDock.Archive.bz2");
    assert_eq!(lookup_ext_info(".cbz").unwrap().icon_file, "archive-generic.ico");
    assert_eq!(lookup_ext_info(".cb7").unwrap().icon_file, "archive-generic.ico");
}

#[cfg(windows)]
mod windows_assoc_tests {
    use super::*;
    use shell_archive::win_assoc::{
        apply_associations_under, capabilities_subkey_under, load_backup_snapshot,
        query_association_status_under, registered_apps_subkey_under,
        restore_all_associations_under,
    };
    use windows_registry::CURRENT_USER;

    struct IsolatedRegGuard {
        base_subkey: String,
    }

    impl IsolatedRegGuard {
        fn new() -> Self {
            let base_subkey = format!(r"Software\NanoDockArchiveTest_{}", std::process::id());
            let _ = CURRENT_USER.remove_tree(&base_subkey);
            CURRENT_USER
                .create(&base_subkey)
                .expect("create isolated HKCU test root");
            Self { base_subkey }
        }
    }

    impl Drop for IsolatedRegGuard {
        fn drop(&mut self) {
            let _ = CURRENT_USER.remove_tree(&self.base_subkey);
        }
    }

    #[test]
    fn isolated_registry_full_register_verify_and_restore() {
        let reg_guard = IsolatedRegGuard::new();
        let temp_dir = TempDirGuard::new("NanoDockAssocFiles");

        let app_dir = temp_dir.path().join("app");
        let icons_dir = app_dir.join("icons");
        fs::create_dir_all(&icons_dir).expect("create fake icons dir");
        let fake_exe = app_dir.join("NanoDock.exe");
        fs::write(&fake_exe, b"fake-exe").expect("create fake exe");
        let zip_icon = icons_dir.join("archive-zip.ico");
        fs::write(&zip_icon, b"fake-ico").expect("create fake zip icon");
        let backup_path = temp_dir.path().join("archive-assoc-backup.json");

        let classes_subkey = format!(r"{}\Classes", reg_guard.base_subkey);
        let classes_root = CURRENT_USER
            .create(&classes_subkey)
            .expect("create isolated Classes root");

        // Seed third-party entries to ensure zero collateral damage.
        classes_root
            .create(r".zip\OpenWithProgids")
            .unwrap()
            .set_string("ThirdParty.Zip", "")
            .unwrap();
        let rar_ext = classes_root.create(".rar").unwrap();
        rar_ext.set_string("", "ThirdParty.Rar").unwrap();
        rar_ext.set_string("PerceivedType", "custom-rar").unwrap();
        classes_root
            .create(r"*\shell\OtherTool\command")
            .unwrap()
            .set_string("", r#""other.exe" "%1""#)
            .unwrap();
        classes_root
            .create(r"Applications\7zFM.exe\shell\open\command")
            .unwrap()
            .set_string("", r#""C:\Program Files\7-Zip\7zFM.exe" "%1""#)
            .unwrap();
        classes_root
            .create(r"SystemFileAssociations\.7z\shell\Other7z\command")
            .unwrap()
            .set_string("", r#""C:\Program Files\7-Zip\7zFM.exe" "%1""#)
            .unwrap();
        CURRENT_USER
            .create(registered_apps_subkey_under(&reg_guard.base_subkey))
            .unwrap()
            .set_string("OtherApp", r"Software\OtherApp\Capabilities")
            .unwrap();

        let all_exts: Vec<String> = SUPPORTED_ASSOC_EXTENSIONS
            .iter()
            .map(|s| (*s).to_string())
            .collect();

        // 1. Register ProgIds, OpenWithProgids, Capabilities, and cascading context menus.
        apply_associations_under(
            &classes_root,
            &reg_guard.base_subkey,
            &backup_path,
            &fake_exe,
            &all_exts,
            true,
        )
        .expect("apply associations under isolated root");

        // Verify ProgId metadata, icon fallback, and open command.
        let zip_prog = classes_root.open("NanoDock.Archive.zip").expect("zip ProgId");
        assert_eq!(zip_prog.get_string("FriendlyTypeName").unwrap(), "ZIP 压缩归档");
        assert_eq!(
            zip_prog.open("DefaultIcon").unwrap().get_string("").unwrap(),
            format!("{},0", zip_icon.display())
        );
        assert_eq!(
            zip_prog
                .open(r"shell\open")
                .unwrap()
                .get_string("FriendlyAppName")
                .unwrap(),
            "NanoArchive (NanoDock)"
        );
        assert_eq!(
            zip_prog
                .open(r"shell\open\command")
                .unwrap()
                .get_string("")
                .unwrap(),
            format!(r#""{}" --archive-open "%1""#, fake_exe.display())
        );

        let sevenz_prog = classes_root.open("NanoDock.Archive.7z").expect("7z ProgId");
        assert_eq!(sevenz_prog.get_string("FriendlyTypeName").unwrap(), "7z 压缩归档");
        assert_eq!(
            sevenz_prog.open("DefaultIcon").unwrap().get_string("").unwrap(),
            format!("{},0", fake_exe.display())
        );
        assert_eq!(
            sevenz_prog
                .open(r"shell\open\command")
                .unwrap()
                .get_string("")
                .unwrap(),
            format!(r#""{}" --archive-open "%1""#, fake_exe.display())
        );

        // Verify Applications\<exe_name> registration and SupportedTypes\.7z.
        let app_reg = classes_root
            .open(r"Applications\NanoDock.exe")
            .expect("Applications\\NanoDock.exe key");
        assert_eq!(
            app_reg.get_string("FriendlyAppName").unwrap(),
            "NanoArchive (NanoDock)"
        );
        assert_eq!(app_reg.get_u32("NanoDock.Owner").unwrap(), 1);
        assert_eq!(
            app_reg
                .open(r"shell\open\command")
                .unwrap()
                .get_string("")
                .unwrap(),
            format!(r#""{}" --archive-open "%1""#, fake_exe.display())
        );
        let supported_types = app_reg.open("SupportedTypes").expect("SupportedTypes key");
        assert_eq!(supported_types.get_string(".7z").unwrap(), "");
        for ext in SUPPORTED_ASSOC_EXTENSIONS {
            assert_eq!(supported_types.get_string(ext).unwrap(), "");
        }

        // Verify OpenWithProgids, PerceivedType, and non-destructive extension default behavior.
        for ext in SUPPORTED_ASSOC_EXTENSIONS {
            let info = lookup_ext_info(ext).unwrap();
            let owp = classes_root
                .open(format!(r"{}\OpenWithProgids", info.extension))
                .expect("OpenWithProgids key");
            assert_eq!(owp.get_string(info.prog_id).unwrap(), "");
        }
        assert_eq!(
            classes_root.open(".zip").unwrap().get_string("").unwrap(),
            "NanoDock.Archive.zip"
        );
        assert_eq!(
            classes_root.open(".7z").unwrap().get_string("").unwrap(),
            "NanoDock.Archive.7z"
        );
        assert_eq!(
            classes_root
                .open(".7z")
                .unwrap()
                .get_string("PerceivedType")
                .unwrap(),
            "compressed"
        );
        assert_eq!(
            classes_root.open(".rar").unwrap().get_string("").unwrap(),
            "ThirdParty.Rar"
        );
        assert_eq!(
            classes_root
                .open(".rar")
                .unwrap()
                .get_string("PerceivedType")
                .unwrap(),
            "custom-rar"
        );

        // Verify Capabilities & RegisteredApplications.
        let caps_path = capabilities_subkey_under(&reg_guard.base_subkey);
        let caps = CURRENT_USER.open(&caps_path).expect("Capabilities key");
        assert_eq!(
            caps.get_string("ApplicationName").unwrap(),
            "NanoArchive (NanoDock)"
        );
        assert!(
            !caps
                .get_string("ApplicationDescription")
                .unwrap()
                .is_empty()
        );
        let file_assoc = caps.open("FileAssociations").expect("FileAssociations key");
        for ext in SUPPORTED_ASSOC_EXTENSIONS {
            let info = lookup_ext_info(ext).unwrap();
            assert_eq!(file_assoc.get_string(ext).unwrap(), info.prog_id);
        }
        let reg_apps = CURRENT_USER
            .open(registered_apps_subkey_under(&reg_guard.base_subkey))
            .expect("RegisteredApplications key");
        assert_eq!(reg_apps.get_string(REGISTERED_APP_NAME).unwrap(), caps_path);

        // Verify cascading compress menus on `*` and `Directory`.
        for base in [r"*\shell\NanoArchive", r"Directory\shell\NanoArchive"] {
            let menu = classes_root.open(base).expect("compress menu key");
            assert_eq!(menu.get_string("MUIVerb").unwrap(), "NanoArchive");
            assert_eq!(menu.get_string("SubCommands").unwrap(), "");
            assert_eq!(
                menu.get_string("Icon").unwrap(),
                format!("{},0", fake_exe.display())
            );
            for (sub, flag) in [
                ("01_quick_zip", "--archive-quick-zip"),
                ("02_quick_7z", "--archive-quick-7z"),
                ("03_compress_ui", "--archive-compress-ui"),
            ] {
                let cmd = menu
                    .open(format!(r"shell\{sub}\command"))
                    .unwrap()
                    .get_string("")
                    .unwrap();
                assert_eq!(cmd, format!(r#""{}" {} "%1""#, fake_exe.display(), flag));
            }
        }

        // Verify cascading extract/open/test menus on archive ProgIds AND SystemFileAssociations\.7z.
        for menu_path in [
            r"NanoDock.Archive.zip\shell\NanoArchive",
            r"NanoDock.Archive.7z\shell\NanoArchive",
            r"SystemFileAssociations\.7z\shell\NanoArchive",
            r"SystemFileAssociations\.zip\shell\NanoArchive",
        ] {
            let menu = classes_root
                .open(menu_path)
                .unwrap_or_else(|e| panic!("missing archive cascading menu {menu_path}: {e}"));
            assert_eq!(menu.get_string("SubCommands").unwrap(), "");
            assert_eq!(menu.get_u32("NanoDock.Owner").unwrap(), 1);
            for (sub, flag) in [
                ("01_extract_smart", "--archive-extract-smart"),
                ("02_extract_here", "--archive-extract-here"),
                ("03_extract_folder", "--archive-extract-folder"),
                ("04_open", "--archive-open"),
                ("05_test", "--archive-test"),
            ] {
                let cmd = menu
                    .open(format!(r"shell\{sub}\command"))
                    .unwrap()
                    .get_string("")
                    .unwrap();
                assert_eq!(cmd, format!(r#""{}" {} "%1""#, fake_exe.display(), flag));
            }
        }

        // Verify status query and backup snapshot persistence.
        let statuses = query_association_status_under(&classes_root, false, &[]);
        assert_eq!(statuses.len(), SUPPORTED_ASSOC_EXTENSIONS.len());
        assert!(statuses.iter().all(|s| s.registered_open_with));
        assert!(
            statuses
                .iter()
                .find(|s| s.extension == ".zip")
                .unwrap()
                .is_user_default
        );
        assert!(
            !statuses
                .iter()
                .find(|s| s.extension == ".rar")
                .unwrap()
                .is_user_default
        );

        let snap = load_backup_snapshot(&backup_path)
            .expect("load backup")
            .expect("backup snapshot exists");
        assert_eq!(snap.version, 1);
        assert_eq!(snap.previous_ext_defaults.get(".zip"), Some(&None));
        assert_eq!(
            snap.previous_ext_defaults.get(".rar"),
            Some(&Some("ThirdParty.Rar".to_string()))
        );

        // 2. Narrow extensions to `.7z` only -> `.zip` stale entries cleaned while `.7z` stays intact.
        apply_associations_under(
            &classes_root,
            &reg_guard.base_subkey,
            &backup_path,
            &fake_exe,
            &[".7z".to_string()],
            true,
        )
        .expect("narrow associations to .7z only");
        assert!(
            classes_root
                .open(r"Applications\NanoDock.exe\SupportedTypes")
                .unwrap()
                .get_string(".7z")
                .is_ok()
        );
        assert!(
            classes_root
                .open(r"Applications\NanoDock.exe\SupportedTypes")
                .unwrap()
                .get_value(".zip")
                .is_err()
        );
        assert!(classes_root.open(r"SystemFileAssociations\.7z\shell\NanoArchive").is_ok());
        assert!(classes_root.open(r"SystemFileAssociations\.zip\shell\NanoArchive").is_err());

        // Toggle context menu off while preserving ProgIds.
        apply_associations_under(
            &classes_root,
            &reg_guard.base_subkey,
            &backup_path,
            &fake_exe,
            &all_exts,
            false,
        )
        .expect("disable context menu only");
        assert!(classes_root.open(r"*\shell\NanoArchive").is_err());
        assert!(classes_root.open(r"SystemFileAssociations\.7z\shell\NanoArchive").is_err());
        assert!(classes_root.open("NanoDock.Archive.zip").is_ok());
        assert!(classes_root.open("NanoDock.Archive.7z").is_ok());

        // Re-enable context menu, then run full restore.
        apply_associations_under(
            &classes_root,
            &reg_guard.base_subkey,
            &backup_path,
            &fake_exe,
            &all_exts,
            true,
        )
        .expect("re-enable context menu");

        // 3. Restore all associations and verify complete cleanup + third-party preservation.
        let restored = restore_all_associations_under(
            &classes_root,
            &reg_guard.base_subkey,
            &backup_path,
        )
        .expect("restore all associations");
        assert!(restored);
        assert!(!backup_path.exists());

        for prog_id in all_progid_names() {
            assert!(
                classes_root.open(prog_id).is_err(),
                "ProgId {prog_id} should be completely removed"
            );
        }
        for ext in SUPPORTED_ASSOC_EXTENSIONS {
            let info = lookup_ext_info(ext).unwrap();
            if let Ok(owp) = classes_root.open(format!(r"{}\OpenWithProgids", info.extension)) {
                assert!(
                    owp.get_value(info.prog_id).is_err(),
                    "OpenWithProgids entry for {ext} should be removed"
                );
            }
        }
        assert!(classes_root.open(r"*\shell\NanoArchive").is_err());
        assert!(classes_root.open(r"Directory\shell\NanoArchive").is_err());
        assert!(classes_root.open(r"Applications\NanoDock.exe").is_err());
        assert!(classes_root.open(r"SystemFileAssociations\.7z\shell\NanoArchive").is_err());
        assert!(CURRENT_USER.open(&caps_path).is_err());
        assert!(
            CURRENT_USER
                .open(registered_apps_subkey_under(&reg_guard.base_subkey))
                .unwrap()
                .get_value(REGISTERED_APP_NAME)
                .is_err()
        );

        // Unclaimed .zip/.7z defaults and PerceivedType cleared; pre-existing third-party values intact!
        assert!(classes_root.open(".zip").unwrap().get_value("").is_err());
        assert!(classes_root.open(".7z").unwrap().get_value("").is_err());
        assert!(classes_root.open(".7z").unwrap().get_value("PerceivedType").is_err());
        assert_eq!(
            classes_root
                .open(r".zip\OpenWithProgids")
                .unwrap()
                .get_string("ThirdParty.Zip")
                .unwrap(),
            ""
        );
        assert_eq!(
            classes_root.open(".rar").unwrap().get_string("").unwrap(),
            "ThirdParty.Rar"
        );
        assert_eq!(
            classes_root
                .open(".rar")
                .unwrap()
                .get_string("PerceivedType")
                .unwrap(),
            "custom-rar"
        );
        assert_eq!(
            classes_root
                .open(r"Applications\7zFM.exe\shell\open\command")
                .unwrap()
                .get_string("")
                .unwrap(),
            r#""C:\Program Files\7-Zip\7zFM.exe" "%1""#
        );
        assert_eq!(
            classes_root
                .open(r"SystemFileAssociations\.7z\shell\Other7z\command")
                .unwrap()
                .get_string("")
                .unwrap(),
            r#""C:\Program Files\7-Zip\7zFM.exe" "%1""#
        );
        assert_eq!(
            classes_root
                .open(r"*\shell\OtherTool\command")
                .unwrap()
                .get_string("")
                .unwrap(),
            r#""other.exe" "%1""#
        );
        assert_eq!(
            CURRENT_USER
                .open(registered_apps_subkey_under(&reg_guard.base_subkey))
                .unwrap()
                .get_string("OtherApp")
                .unwrap(),
            r"Software\OtherApp\Capabilities"
        );

        let after_statuses = query_association_status_under(&classes_root, false, &[]);
        assert!(after_statuses.iter().all(|s| !s.registered_open_with && !s.is_user_default));
    }
}
