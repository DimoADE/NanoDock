use std::sync::atomic::{AtomicU64, Ordering};

use super::{ShellSettings, ShellSettingsStore};

static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

fn unique_temp_dir(label: &str) -> std::path::PathBuf {
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "nanodock-settings-p2-04-{label}-{}-{seq}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

#[test]
fn p2_04_missing_file_seeds_and_persists_defaults() {
    let dir = unique_temp_dir("missing");
    let path = dir.join("settings.json");
    assert!(!path.exists());

    let store = ShellSettingsStore::load_or_default_at(path.clone());
    assert!(path.exists(), "missing settings.json should be initialized");
    assert_eq!(store.settings().schema_version, super::SHELL_SETTINGS_SCHEMA_VERSION);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn p2_04_corrupt_json_preserves_original_file_and_writes_corrupt_backup() {
    let dir = unique_temp_dir("corrupt");
    let path = dir.join("settings.json");
    let corrupt_raw = "{\"schema_version\": 8, \"language\": \"zh-CN\", \"broken\": [}";
    std::fs::write(&path, corrupt_raw).expect("write corrupt settings.json");

    let store = ShellSettingsStore::load_or_default_at(path.clone());
    // In-memory defaults are usable.
    assert_eq!(store.settings(), &ShellSettings::default().normalized());
    // Original file on disk must NOT be overwritten on load.
    assert_eq!(
        std::fs::read_to_string(&path).expect("read original settings.json"),
        corrupt_raw
    );
    // One-time .corrupt backup preserves raw bytes for recovery.
    let backup = dir.join("settings.json.corrupt");
    assert_eq!(
        std::fs::read_to_string(&backup).expect("read settings.json.corrupt"),
        corrupt_raw
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn p2_04_read_error_does_not_overwrite_and_setter_failure_leaves_memory_unchanged() {
    let dir = unique_temp_dir("io-error");
    // Point settings path at a directory so both read_to_string and atomic replace fail.
    let dir_as_file = dir.join("settings.json");
    std::fs::create_dir_all(&dir_as_file).expect("create directory at settings path");

    let mut store = ShellSettingsStore::load_or_default_at(dir_as_file.clone());
    assert!(
        dir_as_file.is_dir(),
        "load_or_seed_at must not overwrite path on read I/O error"
    );

    let before = store.settings().clone();
    let err = store.set_show_recents(!before.show_recents);
    assert!(err.is_err(), "setter must fail when target path is a directory");
    assert_eq!(
        store.settings(),
        &before,
        "failed single-field setter must not mutate in-memory settings"
    );

    let err_size = store.set_dock_icon_size_dip(if before.dock_icon_size_dip == 44 { 60 } else { 44 });
    assert!(err_size.is_err());
    assert_eq!(store.settings(), &before);

    let _ = std::fs::remove_dir_all(&dir);
}
