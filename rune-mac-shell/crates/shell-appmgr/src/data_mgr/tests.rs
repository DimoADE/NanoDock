use std::fs;
use std::path::{Path, PathBuf};

use crate::data_mgr::cache::{clean_app_cache, is_safe_cache_dir};
use crate::data_mgr::junction::{
    create_directory_junction, migrate_directory_atomic,
    migrate_directory_atomic_with_junction_fn, read_directory_junction,
    remove_directory_junction, revert_migrated_directory,
};
use crate::data_mgr::reparse::{
    build_mount_point_reparse_buffer, parse_mount_point_reparse_buffer,
};
use crate::data_mgr::storage::{
    analyze_app_storage, is_directory_junction_or_reparse, measure_dir_size_safe,
};
use crate::model::{
    AppDataPath, AppDataPathKind, AppMgrError, AppRecord, MigrationPlan, MigrationStage,
};

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "nano_appmgr_datamgr_{}_{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp test dir");
        Self(dir)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn safe_cache_dir_rejects_system_user_docs_and_accepts_whitelisted_subdirs() {
    // Strictly rejected paths.
    assert!(!is_safe_cache_dir(Path::new(r"C:\")));
    assert!(!is_safe_cache_dir(Path::new(r"C:\Windows")));
    assert!(!is_safe_cache_dir(Path::new(r"C:\Windows\Temp")));
    assert!(!is_safe_cache_dir(Path::new(r"C:\Program Files\MyApp")));
    assert!(!is_safe_cache_dir(Path::new(r"C:\Program Files\WindowsApps\Foo\Cache")));
    assert!(!is_safe_cache_dir(Path::new(r"C:\Users\Alice\Documents\Cache")));
    assert!(!is_safe_cache_dir(Path::new(r"C:\Users\Alice\AppData\Local\MyApp")));
    assert!(!is_safe_cache_dir(Path::new(r"C:\Users\Alice\AppData\Local\MyApp\UserData")));
    assert!(!is_safe_cache_dir(Path::new(r"C:\Users\Alice\AppData\Local\Temp")));
    assert!(!is_safe_cache_dir(Path::new(r"relative\GPUCache")));
    assert!(!is_safe_cache_dir(Path::new(r"C:\Users\Alice\AppData\Local\..\Windows\Temp")));

    // Explicitly allowed cache/log subdirectories.
    assert!(is_safe_cache_dir(Path::new(
        r"C:\Users\Alice\AppData\Local\MyApp\GPUCache"
    )));
    assert!(is_safe_cache_dir(Path::new(
        r"C:\Users\Alice\AppData\Roaming\ElectronApp\Code Cache"
    )));
    assert!(is_safe_cache_dir(Path::new(
        r"C:\Users\Alice\AppData\Local\MyApp\Crashpad\reports"
    )));
    assert!(is_safe_cache_dir(Path::new(
        r"C:\Users\Alice\AppData\Local\MyApp\logs"
    )));
}

#[test]
fn clean_app_cache_deletes_only_safe_cache_files_and_reports_freed_bytes() {
    let root = TempDirGuard::new("cache_clean");
    let app_dir = root.0.join("DemoElectronApp");
    let gpu_cache = app_dir.join("GPUCache");
    let code_cache = app_dir.join("Code Cache").join("js");
    let user_data = app_dir.join("UserData");

    fs::create_dir_all(&gpu_cache).unwrap();
    fs::create_dir_all(&code_cache).unwrap();
    fs::create_dir_all(&user_data).unwrap();

    fs::write(gpu_cache.join("shader_0.bin"), vec![0xAA; 1024]).unwrap();
    fs::write(gpu_cache.join("keep.sqlite"), b"precious_db").unwrap();
    fs::write(code_cache.join("bundle.cache"), vec![0xBB; 2048]).unwrap();
    fs::write(user_data.join("chat.db"), vec![0xCC; 4096]).unwrap();

    let paths = vec![
        AppDataPath {
            label: "GPUCache".into(),
            path: gpu_cache.clone(),
            kind: AppDataPathKind::Cache,
            size_bytes: 1024,
            is_junction: false,
            junction_target: None,
        },
        AppDataPath {
            label: "Code Cache".into(),
            path: app_dir.join("Code Cache"),
            kind: AppDataPathKind::Cache,
            size_bytes: 2048,
            is_junction: false,
            junction_target: None,
        },
        // Even if someone passes a UserData path mislabeled as Cache, safety boundary refuses it.
        AppDataPath {
            label: "Fake Cache".into(),
            path: user_data.clone(),
            kind: AppDataPathKind::Cache,
            size_bytes: 4096,
            is_junction: false,
            junction_target: None,
        },
    ];

    let freed = clean_app_cache(&paths).expect("clean_app_cache should succeed");
    assert_eq!(freed, 1024 + 2048);
    assert!(!gpu_cache.join("shader_0.bin").exists());
    assert!(gpu_cache.join("keep.sqlite").exists(), "protected db file must be preserved");
    assert!(!code_cache.join("bundle.cache").exists());
    assert!(user_data.join("chat.db").exists(), "non-whitelisted UserData must be untouched");
}

#[test]
fn analyze_app_storage_separates_program_user_data_and_cache_without_double_counting() {
    let root = TempDirGuard::new("storage_breakdown");
    let install_dir = root.0.join("Install");
    let profile_dir = root.0.join("Profile");
    let cache_dir = profile_dir.join("Cache");
    let logs_dir = profile_dir.join("logs");

    fs::create_dir_all(&install_dir).unwrap();
    fs::create_dir_all(&cache_dir).unwrap();
    fs::create_dir_all(&logs_dir).unwrap();

    fs::write(install_dir.join("app.exe"), vec![1u8; 500]).unwrap();
    fs::write(profile_dir.join("settings.json"), vec![2u8; 300]).unwrap();
    fs::write(cache_dir.join("entry.bin"), vec![3u8; 700]).unwrap();
    fs::write(logs_dir.join("app.log"), vec![4u8; 200]).unwrap();

    let app = AppRecord {
        id: "demo-app".into(),
        name: "DemoApp_Unique_Test_9981".into(),
        install_dir: Some(install_dir),
        data_paths: vec![AppDataPath {
            label: "Profile".into(),
            path: profile_dir,
            kind: AppDataPathKind::UserData,
            ..Default::default()
        }],
        ..Default::default()
    };

    let (breakdown, discovered) = analyze_app_storage(&app);
    assert_eq!(breakdown.program_bytes, 500);
    assert_eq!(breakdown.user_data_bytes, 300);
    assert_eq!(breakdown.cache_bytes, 900);
    assert_eq!(breakdown.total_bytes(), 1700);
    assert!(discovered.len() >= 4);
}

#[test]
fn reparse_buffer_round_trip_encodes_and_decodes_mount_point() {
    let target = PathBuf::from(r"D:\AppData\My App");
    let buf = build_mount_point_reparse_buffer(&target).expect("encode reparse buffer");
    let parsed = parse_mount_point_reparse_buffer(&buf).expect("decode reparse buffer");
    assert_eq!(parsed, target);
}

#[cfg(windows)]
#[test]
fn real_ntfs_junction_atomic_migrate_and_revert_end_to_end() {
    let root = TempDirGuard::new("ntfs_e2e");
    let src_dir = root.0.join("OriginAppData");
    let dst_dir = root.0.join("MovedDrive").join("OriginAppData");

    // Populate nested files inside source directory.
    fs::create_dir_all(src_dir.join("nested").join("deep")).unwrap();
    fs::write(src_dir.join("root.txt"), b"hello-root-payload").unwrap();
    fs::write(src_dir.join("nested").join("config.json"), b"{\"theme\":\"dark\"}").unwrap();
    fs::write(
        src_dir.join("nested").join("deep").join("blob.bin"),
        vec![0x5Au8; 4096],
    )
    .unwrap();

    let expected_bytes = 18 + 16 + 4096;
    assert_eq!(measure_dir_size_safe(&src_dir, 16), expected_bytes);

    let plan = MigrationPlan {
        app_id: "test-app".into(),
        app_name: "Test App".into(),
        source_dir: src_dir.clone(),
        target_dir: dst_dir.clone(),
        estimated_bytes: expected_bytes,
    };

    let mut stages = Vec::new();
    let result = migrate_directory_atomic(&plan, |p| stages.push(p.stage))
        .expect("migrate_directory_atomic should succeed on real NTFS");

    assert!(!result.rolled_back);
    assert_eq!(result.files_verified, 3);
    assert_eq!(result.bytes_moved, expected_bytes);
    assert!(stages.contains(&MigrationStage::Validating));
    assert!(stages.contains(&MigrationStage::CopyingFiles));
    assert!(stages.contains(&MigrationStage::VerifyingIntegrity));
    assert!(stages.contains(&MigrationStage::SwitchingJunction));
    assert_eq!(stages.last(), Some(&MigrationStage::Completed));

    // Verify original path is now an NTFS Directory Junction pointing to `dst_dir`.
    assert!(is_directory_junction_or_reparse(&src_dir));
    let linked_target = read_directory_junction(&src_dir)
        .expect("read_directory_junction")
        .expect("must be a mount point junction");
    assert_eq!(
        fs::canonicalize(&linked_target).unwrap(),
        fs::canonicalize(&dst_dir).unwrap()
    );

    // Cycle-safe measurement must not recurse into a junction itself.
    assert_eq!(measure_dir_size_safe(&src_dir, 16), 0);
    assert_eq!(measure_dir_size_safe(&dst_dir, 16), expected_bytes);

    // Transparent reads through the original path must return identical file contents!
    assert_eq!(fs::read(src_dir.join("root.txt")).unwrap(), b"hello-root-payload");
    assert_eq!(
        fs::read(src_dir.join("nested").join("config.json")).unwrap(),
        b"{\"theme\":\"dark\"}"
    );
    assert_eq!(
        fs::read(src_dir.join("nested").join("deep").join("blob.bin")).unwrap(),
        vec![0x5Au8; 4096]
    );

    // Backup staging folder must have been cleaned up.
    assert!(!root.0.join("OriginAppData.__nano_migrate_bak").exists());

    // Now revert back to original local directory.
    let mut revert_stages = Vec::new();
    let revert_res = revert_migrated_directory(&src_dir, |p| revert_stages.push(p.stage))
        .expect("revert_migrated_directory should succeed");
    assert_eq!(revert_res.files_verified, 3);
    assert_eq!(revert_res.bytes_moved, expected_bytes);
    assert_eq!(revert_stages.last(), Some(&MigrationStage::Completed));

    // Original path must be a regular non-junction directory with 100% intact data.
    assert!(!is_directory_junction_or_reparse(&src_dir));
    assert_eq!(read_directory_junction(&src_dir).unwrap(), None);
    assert!(!dst_dir.exists(), "old target directory should be cleaned after revert");
    assert_eq!(fs::read(src_dir.join("root.txt")).unwrap(), b"hello-root-payload");
    assert_eq!(
        fs::read(src_dir.join("nested").join("deep").join("blob.bin")).unwrap(),
        vec![0x5Au8; 4096]
    );
}

#[cfg(windows)]
#[test]
fn migrate_directory_atomic_rolls_back_cleanly_when_junction_creation_fails() {
    let root = TempDirGuard::new("ntfs_rollback");
    let src_dir = root.0.join("OriginalData");
    let dst_dir = root.0.join("TargetData");

    fs::create_dir_all(src_dir.join("sub")).unwrap();
    fs::write(src_dir.join("important.dat"), b"do-not-lose-me").unwrap();
    fs::write(src_dir.join("sub").join("state.bin"), b"12345678").unwrap();

    let plan = MigrationPlan {
        app_id: "rollback-app".into(),
        app_name: "Rollback App".into(),
        source_dir: src_dir.clone(),
        target_dir: dst_dir.clone(),
        estimated_bytes: 22,
    };

    let mut stages = Vec::new();
    let err = migrate_directory_atomic_with_junction_fn(
        &plan,
        |p| stages.push(p.stage),
        |_link, _target| Err(AppMgrError::Io("simulated FSCTL_SET_REPARSE_POINT failure".into())),
    )
    .expect_err("simulated junction failure must return error");

    assert!(matches!(err, AppMgrError::Io(_)));
    assert_eq!(stages.last(), Some(&MigrationStage::RolledBack));

    // Original directory must be atomically restored intact, and target/backup cleaned up.
    assert!(src_dir.is_dir());
    assert!(!is_directory_junction_or_reparse(&src_dir));
    assert_eq!(fs::read(src_dir.join("important.dat")).unwrap(), b"do-not-lose-me");
    assert_eq!(fs::read(src_dir.join("sub").join("state.bin")).unwrap(), b"12345678");
    assert!(!dst_dir.exists(), "failed target staging directory must be removed");
    assert!(!root.0.join("OriginalData.__nano_migrate_bak").exists());
}

#[cfg(windows)]
#[test]
fn junction_primitives_and_validation_reject_invalid_targets() {
    let root = TempDirGuard::new("ntfs_primitives");
    let target = root.0.join("RealDir");
    let link = root.0.join("LinkDir");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("hello.txt"), b"ok").unwrap();

    create_directory_junction(&link, &target).expect("create junction");
    assert!(is_directory_junction_or_reparse(&link));
    assert_eq!(fs::read(link.join("hello.txt")).unwrap(), b"ok");

    // Removing the junction deletes only the link, leaving target intact.
    remove_directory_junction(&link).expect("remove junction");
    assert!(!link.exists());
    assert_eq!(fs::read(target.join("hello.txt")).unwrap(), b"ok");

    // Reject migrating a protected system path or overlapping target.
    let protected = MigrationPlan {
        source_dir: PathBuf::from(r"C:\Windows"),
        target_dir: root.0.join("out"),
        ..Default::default()
    };
    assert!(matches!(
        migrate_directory_atomic(&protected, |_| {}),
        Err(AppMgrError::ProtectedTarget(_))
    ));

    let overlapping = MigrationPlan {
        source_dir: target.clone(),
        target_dir: target.join("child"),
        ..Default::default()
    };
    assert!(matches!(
        migrate_directory_atomic(&overlapping, |_| {}),
        Err(AppMgrError::InvalidInput(_))
    ));
}

#[cfg(windows)]
#[test]
fn list_ntfs_migration_volumes_includes_system_drive_with_space_metrics() {
    let volumes = super::list_ntfs_migration_volumes();
    assert!(!volumes.is_empty(), "expected at least one fixed NTFS volume");
    assert!(
        volumes.iter().any(|v| v.is_system_drive && v.total_bytes > 0),
        "expected system drive in migration volumes: {volumes:?}"
    );
}

#[cfg(windows)]
#[test]
fn p1_03_migration_rejects_nested_junctions_instead_of_silently_dropping_them() {
    let root = TempDirGuard::new("p1_03_nested_junction");
    let src_dir = root.0.join("AppDataWithLink");
    let external_target = root.0.join("ExternalTarget");
    let nested_link = src_dir.join("linked_plugins");
    let dst_dir = root.0.join("MovedTarget");

    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&external_target).unwrap();
    fs::write(src_dir.join("normal.txt"), b"ok").unwrap();
    fs::write(external_target.join("plugin.dll"), b"plugin").unwrap();
    create_directory_junction(&nested_link, &external_target).expect("create nested junction");

    let plan = MigrationPlan {
        app_id: "nested-link-app".into(),
        app_name: "Nested Link App".into(),
        source_dir: src_dir.clone(),
        target_dir: dst_dir.clone(),
        estimated_bytes: 2,
    };

    let err = migrate_directory_atomic(&plan, |_| {})
        .expect_err("source containing nested junction must be rejected before copying");
    assert!(matches!(err, AppMgrError::InvalidInput(_)));
    assert!(nested_link.exists());
    assert!(!dst_dir.exists());
}

#[cfg(windows)]
#[test]
fn p1_03_failed_rollback_does_not_report_rolled_back_and_preserves_backup() {
    let root = TempDirGuard::new("p1_03_failed_rollback");
    let src_dir = root.0.join("OriginData");
    let dst_dir = root.0.join("MovedData");
    fs::create_dir_all(&src_dir).unwrap();
    fs::write(src_dir.join("keep.dat"), b"precious").unwrap();

    let plan = MigrationPlan {
        app_id: "rollback-fail".into(),
        app_name: "Rollback Fail".into(),
        source_dir: src_dir.clone(),
        target_dir: dst_dir.clone(),
        estimated_bytes: 8,
    };

    let mut stages = Vec::new();
    let err = migrate_directory_atomic_with_junction_fn(
        &plan,
        |p| stages.push(p.stage),
        |link, _target| {
            // Simulate a non-empty obstacle created at `link` so rollback rename cannot succeed.
            fs::create_dir_all(link).unwrap();
            fs::write(link.join("blocker.tmp"), b"x").unwrap();
            Err(AppMgrError::Io("simulated junction failure".into()))
        },
    )
    .expect_err("junction + rollback failure must return Err");

    let msg = err.to_string();
    assert!(msg.contains("backup preserved"), "error must expose preserved backup path: {msg}");
    assert!(
        !stages.contains(&MigrationStage::RolledBack),
        "must NOT emit RolledBack when restoring original directory failed: {stages:?}"
    );
    let backup_dir = root.0.join("OriginData.__nano_migrate_bak");
    assert_eq!(
        fs::read(backup_dir.join("keep.dat")).unwrap(),
        b"precious",
        "original backup must remain preserved on disk"
    );
    assert_eq!(
        fs::read(dst_dir.join("keep.dat")).unwrap(),
        b"precious",
        "target copy must also remain preserved when rollback fails"
    );
}
