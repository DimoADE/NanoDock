//! Dedicated unit tests for `data_mgr::storage`: cycle-safe directory size measurement,
//! NTFS reparse-point / junction skipping, multi-path aggregation & deduplication, missing-path
//! handling, and heuristic AppData folder safety boundaries.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::data_mgr::junction::{create_directory_junction, remove_directory_junction};
use crate::data_mgr::storage::{
    analyze_app_storage, build_app_folder_candidates, build_publisher_candidates,
    is_directory_junction_or_reparse, is_safe_folder_token, measure_dir_size_safe,
    strip_trailing_version_token,
};
use crate::model::{AppDataPath, AppDataPathKind, AppRecord, AppStorageBreakdown};

static STORAGE_TEST_SEQ: AtomicU64 = AtomicU64::new(1);

struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new(label: &str) -> Self {
        let seq = STORAGE_TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "appmgr_storage_ut_{}_{}_{label}",
            std::process::id(),
            seq
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create storage test scratch dir");
        Self(dir)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct JunctionGuard(PathBuf);

impl Drop for JunctionGuard {
    fn drop(&mut self) {
        let _ = remove_directory_junction(&self.0);
    }
}

#[test]
fn measure_dir_size_safe_handles_missing_empty_single_file_nested_and_max_depth() {
    let scratch = ScratchDir::new("sizes_and_depth");

    // Nonexistent path and empty dir both measure as 0.
    assert_eq!(measure_dir_size_safe(&scratch.0.join("does_not_exist"), 16), 0);
    let empty_dir = scratch.0.join("empty");
    fs::create_dir_all(&empty_dir).expect("create empty dir");
    assert_eq!(measure_dir_size_safe(&empty_dir, 16), 0);

    // Single file directly passed returns exact byte length.
    let solo = scratch.0.join("solo.bin");
    fs::write(&solo, vec![0xAB; 321]).expect("write solo");
    assert_eq!(measure_dir_size_safe(&solo, 0), 321);

    // Multi-level tree verifies depth limiting (`max_depth`).
    let tree = scratch.0.join("tree");
    let lvl1 = tree.join("lvl1");
    let lvl2 = lvl1.join("lvl2");
    fs::create_dir_all(&lvl2).expect("create nested tree");
    fs::write(tree.join("d0.bin"), vec![1u8; 100]).expect("write d0");
    fs::write(lvl1.join("d1.bin"), vec![2u8; 250]).expect("write d1");
    fs::write(lvl2.join("d2.bin"), vec![3u8; 400]).expect("write d2");

    assert_eq!(measure_dir_size_safe(&tree, 0), 100);
    assert_eq!(measure_dir_size_safe(&tree, 1), 350);
    assert_eq!(measure_dir_size_safe(&tree, 2), 750);
    assert_eq!(measure_dir_size_safe(&tree, 32), 750);
}

#[cfg(windows)]
#[test]
fn measure_dir_size_safe_skips_reparse_points_and_prevents_self_referencing_cycle() {
    let scratch = ScratchDir::new("reparse_and_cycle");
    let external = scratch.0.join("external_huge");
    fs::create_dir_all(&external).expect("create external dir");
    fs::write(external.join("huge.bin"), vec![0xEE; 8192]).expect("write external huge");

    let tree = scratch.0.join("app_tree");
    let sub = tree.join("sub");
    fs::create_dir_all(&sub).expect("create app_tree/sub");
    fs::write(tree.join("real_root.dat"), vec![1u8; 512]).expect("write real_root");
    fs::write(sub.join("real_sub.dat"), vec![2u8; 256]).expect("write real_sub");

    // 1. Junction pointing to external directory must be skipped (not double-counted).
    let ext_link = tree.join("ext_link");
    create_directory_junction(&ext_link, &external).expect("create external junction");
    let _ext_guard = JunctionGuard(ext_link.clone());

    // 2. Self-referencing cycle (`app_tree/sub/loop_back -> app_tree`) must terminate cleanly.
    let cycle_link = sub.join("loop_back");
    create_directory_junction(&cycle_link, &tree).expect("create cycle junction");
    let _cycle_guard = JunctionGuard(cycle_link.clone());

    assert!(is_directory_junction_or_reparse(&ext_link));
    assert!(is_directory_junction_or_reparse(&cycle_link));
    assert!(!is_directory_junction_or_reparse(&tree));
    assert!(!is_directory_junction_or_reparse(&scratch.0.join("missing")));

    // Measuring the junction itself returns 0; measuring the parent sums only real files.
    assert_eq!(measure_dir_size_safe(&ext_link, 16), 0);
    assert_eq!(measure_dir_size_safe(&cycle_link, 16), 0);
    assert_eq!(measure_dir_size_safe(&tree, 32), 512 + 256);
}

#[test]
fn analyze_app_storage_aggregates_multi_paths_dedups_and_handles_missing_entries() {
    let scratch = ScratchDir::new("multi_path_agg");
    let install_dir = scratch.0.join("Binaries");
    let extra_install = scratch.0.join("Plugins");
    let user_dir = scratch.0.join("Profile");
    let explicit_cache = scratch.0.join("StandaloneCache");
    let explicit_logs = scratch.0.join("StandaloneLogs");

    for dir in [
        &install_dir,
        &extra_install,
        &user_dir,
        &explicit_cache,
        &explicit_logs,
    ] {
        fs::create_dir_all(dir).expect("create dir");
    }
    fs::write(install_dir.join("main.exe"), vec![1u8; 1000]).expect("write main.exe");
    fs::write(extra_install.join("ext.dll"), vec![2u8; 400]).expect("write ext.dll");
    fs::write(user_dir.join("prefs.json"), vec![3u8; 300]).expect("write prefs.json");
    fs::write(explicit_cache.join("c.bin"), vec![4u8; 600]).expect("write cache");
    fs::write(explicit_logs.join("l.log"), vec![5u8; 150]).expect("write log");

    // Include duplicate paths (different casing + trailing slash) and non-existent paths.
    let dup_user_path = PathBuf::from(format!("{}\\", user_dir.to_string_lossy().to_uppercase()));
    let app = AppRecord {
        id: "multi-agg-test".into(),
        name: "UniqueStorageAggTestApp_7741".into(),
        install_dir: Some(install_dir.clone()),
        storage: AppStorageBreakdown {
            program_bytes: 99_999, // Overridden by real measured install_dir bytes.
            ..Default::default()
        },
        data_paths: vec![
            AppDataPath {
                label: "Duplicate Install".into(),
                path: install_dir,
                kind: AppDataPathKind::InstallDir,
                ..Default::default()
            },
            AppDataPath {
                label: "Plugins".into(),
                path: extra_install,
                kind: AppDataPathKind::InstallDir,
                ..Default::default()
            },
            AppDataPath {
                label: "Profile".into(),
                path: user_dir,
                kind: AppDataPathKind::UserData,
                ..Default::default()
            },
            AppDataPath {
                label: "Profile Dup".into(),
                path: dup_user_path,
                kind: AppDataPathKind::UserData,
                ..Default::default()
            },
            AppDataPath {
                label: "Standalone Cache".into(),
                path: explicit_cache,
                kind: AppDataPathKind::Cache,
                ..Default::default()
            },
            AppDataPath {
                label: "Standalone Logs".into(),
                path: explicit_logs,
                kind: AppDataPathKind::Logs,
                ..Default::default()
            },
            AppDataPath {
                label: "Missing Path".into(),
                path: scratch.0.join("nonexistent_data_dir"),
                kind: AppDataPathKind::UserData,
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    let (breakdown, discovered) = analyze_app_storage(&app);
    assert_eq!(breakdown.program_bytes, 1400);
    assert_eq!(breakdown.user_data_bytes, 300);
    assert_eq!(breakdown.cache_bytes, 750);
    assert_eq!(breakdown.total_bytes(), 2450);
    assert_eq!(discovered.len(), 5, "duplicates and missing paths must be excluded");

    // When install_dir is missing on disk, fallback preserves registry EstimatedSize.
    let missing_install_app = AppRecord {
        id: "missing-install".into(),
        name: "UniqueMissingInstallApp_7742".into(),
        install_dir: Some(scratch.0.join("missing_install_dir")),
        storage: AppStorageBreakdown {
            program_bytes: 42_000,
            ..Default::default()
        },
        ..Default::default()
    };
    let (fallback_bd, fallback_paths) = analyze_app_storage(&missing_install_app);
    assert_eq!(fallback_bd.program_bytes, 42_000);
    assert_eq!(fallback_bd.user_data_bytes, 0);
    assert_eq!(fallback_bd.cache_bytes, 0);
    assert!(fallback_paths.is_empty());
}

#[cfg(windows)]
#[test]
fn analyze_app_storage_handles_migrated_junction_nested_caches_and_dangling_link() {
    let scratch = ScratchDir::new("migrated_and_dangling");
    let migrated_target = scratch.0.join("DriveD").join("DemoProfile");
    let code_cache = migrated_target.join("Default").join("Code Cache");
    let crash_reports = migrated_target.join("Crashpad").join("reports");
    let logs = migrated_target.join("logs");

    fs::create_dir_all(&code_cache).expect("create Code Cache");
    fs::create_dir_all(&crash_reports).expect("create Crashpad/reports");
    fs::create_dir_all(&logs).expect("create logs");

    fs::write(migrated_target.join("user.db"), vec![1u8; 900]).expect("write user.db");
    fs::write(code_cache.join("v8.bin"), vec![2u8; 500]).expect("write code cache");
    fs::write(crash_reports.join("dump.dmp"), vec![3u8; 250]).expect("write crash report");
    fs::write(logs.join("run.log"), vec![4u8; 100]).expect("write log");

    let origin_link = scratch.0.join("OriginProfile");
    create_directory_junction(&origin_link, &migrated_target).expect("create migrated junction");
    let _migrated_guard = JunctionGuard(origin_link.clone());

    // Dangling junction whose target is deleted after creation.
    let temp_target = scratch.0.join("TempWillDelete");
    fs::create_dir_all(&temp_target).expect("create temp target");
    let dangling_link = scratch.0.join("DanglingProfile");
    create_directory_junction(&dangling_link, &temp_target).expect("create dangling junction");
    let _dangling_guard = JunctionGuard(dangling_link.clone());
    fs::remove_dir_all(&temp_target).expect("delete dangling target");

    let app = AppRecord {
        id: "migrated-app".into(),
        name: "UniqueMigratedStorageApp_7743".into(),
        data_paths: vec![
            AppDataPath {
                label: "User Data".into(),
                path: origin_link.clone(),
                kind: AppDataPathKind::UserData,
                ..Default::default()
            },
            AppDataPath {
                label: "Dangling".into(),
                path: dangling_link,
                kind: AppDataPathKind::UserData,
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    let (breakdown, discovered) = analyze_app_storage(&app);
    assert_eq!(breakdown.user_data_bytes, 900);
    assert_eq!(breakdown.cache_bytes, 500 + 250 + 100);
    assert_eq!(breakdown.total_bytes(), 1750);

    let migrated_entry = discovered
        .iter()
        .find(|p| p.path == origin_link)
        .expect("migrated entry discovered");
    assert_eq!(migrated_entry.kind, AppDataPathKind::Migrated);
    assert!(migrated_entry.is_junction);
    assert!(migrated_entry.junction_target.is_some());
}

#[test]
fn storage_folder_candidate_safety_boundary_rejects_generic_and_traversal_tokens() {
    // Reject generic OS/AppData names, short tokens (<3), and path traversal/drive chars.
    for blocked in [
        "",
        "ab",
        "Microsoft",
        "windows",
        "Common",
        "Temp",
        "tmp",
        "Cache",
        "Packages",
        "Programs",
        "Local",
        "Roaming",
        r"..\Windows",
        "foo/bar",
        r"foo\bar",
        "C:evil",
    ] {
        assert!(
            !is_safe_folder_token(blocked),
            "expected unsafe folder token to be rejected: '{blocked}'"
        );
    }

    assert!(is_safe_folder_token("AcmeStudio"));
    assert!(is_safe_folder_token("Cursor"));

    assert_eq!(strip_trailing_version_token("OpenMausBot 0.1.146"), "OpenMausBot");
    assert_eq!(strip_trailing_version_token("DemoTool v2.3.4"), "DemoTool");
    assert_eq!(strip_trailing_version_token("DemoTool 2025"), "DemoTool 2025");

    let app = AppRecord {
        name: "Acme Studio (User) 1.2.3".into(),
        executable_path: Some(PathBuf::from(r"C:\Program Files\Acme\acmestudio.exe")),
        ..Default::default()
    };
    let candidates = build_app_folder_candidates(&app);
    assert!(candidates.iter().any(|c| c == "Acme Studio (User) 1.2.3"));
    assert!(candidates.iter().any(|c| c == "Acme Studio"));
    assert!(candidates.iter().any(|c| c == "acmestudio"));

    let pub_candidates = build_publisher_candidates("Acme Tools Inc.");
    assert!(pub_candidates.iter().any(|c| c == "Acme Tools Inc."));
    assert!(pub_candidates.iter().any(|c| c == "Acme Tools"));

    // Generic publisher like "Microsoft Corporation" must not yield bare "Microsoft".
    let ms_candidates = build_publisher_candidates("Microsoft Corporation");
    assert!(!ms_candidates.iter().any(|c| c.eq_ignore_ascii_case("microsoft")));

    // Sanity check Path helper on non-existent target.
    assert!(!is_directory_junction_or_reparse(Path::new(
        r"C:\NonExistent_Storage_Boundary_Test_Path"
    )));
}
