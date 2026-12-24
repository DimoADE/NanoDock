use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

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

    // Debounced update against an unwritable directory target must also fail fast without mutating memory.
    let mut bad_next = before.clone();
    bad_next.dock_auto_hide = !before.dock_auto_hide;
    assert!(
        store.update_debounced(bad_next).is_err(),
        "update_debounced must reject unwritable directory target"
    );
    assert_eq!(store.settings(), &before);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn debounced_settings_coalesces_high_frequency_writes_and_flushes_on_drop() {
    let dir = unique_temp_dir("debounce-drop");
    let path = dir.join("settings.json");

    {
        let mut store =
            ShellSettingsStore::load_or_default_with_debounce(path.clone(), Duration::from_secs(5));
        let initial_on_disk = std::fs::read_to_string(&path).expect("initial settings.json");

        // Simulate a 40-step slider drag on the UI thread.
        for size in 32..=72 {
            let mut next = store.settings().clone();
            next.dock_icon_size_dip = size;
            next.dock_magnify_percent = 100 + (size - 32) * 2;
            store
                .update_debounced(next)
                .expect("debounced update should succeed without blocking");
        }
        store.settings_mut().dock_auto_hide = true;
        store.save_debounced();

        assert!(
            store.has_pending_write(),
            "debounced updates must remain queued before the 5s window expires"
        );
        assert_eq!(
            std::fs::read_to_string(&path).expect("read settings.json during debounce"),
            initial_on_disk,
            "high-frequency debounced updates must not perform synchronous disk writes"
        );
        // Dropping `store` must synchronously flush the coalesced final state.
    }

    let reloaded = ShellSettingsStore::load_or_default_at(path);
    assert_eq!(reloaded.settings().dock_icon_size_dip, 72);
    assert_eq!(reloaded.settings().dock_magnify_percent, 180);
    assert!(reloaded.settings().dock_auto_hide);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn debounced_settings_auto_persists_after_window_and_explicit_flush_persists_immediately() {
    let dir = unique_temp_dir("debounce-flush");
    let path = dir.join("settings.json");

    // 1. Short debounce window persists automatically in the background without calling flush().
    {
        let mut store = ShellSettingsStore::load_or_default_with_debounce(
            path.clone(),
            Duration::from_millis(60),
        );
        for size in [40, 48, 56, 64] {
            let mut next = store.settings().clone();
            next.dock_icon_size_dip = size;
            store.update_debounced(next).expect("schedule debounced write");
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        while store.has_pending_write() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(
            !store.has_pending_write(),
            "background writer must drain pending settings after debounce window"
        );
        let reloaded = ShellSettingsStore::load_or_default_at(path.clone());
        assert_eq!(reloaded.settings().dock_icon_size_dip, 64);
    }

    // 2. Explicit `flush()` immediately writes queued changes before a long debounce expires.
    {
        let mut store =
            ShellSettingsStore::load_or_default_with_debounce(path.clone(), Duration::from_secs(10));
        let mut next = store.settings().clone();
        next.dock_icon_size_dip = 52;
        next.dock_magnify_percent = 165;
        store.update_debounced(next).expect("queue debounced update");
        assert!(store.has_pending_write());
        store.flush().expect("explicit flush must persist immediately");
        assert!(!store.has_pending_write());

        let reloaded = ShellSettingsStore::load_or_default_at(path.clone());
        assert_eq!(reloaded.settings().dock_icon_size_dip, 52);
        assert_eq!(reloaded.settings().dock_magnify_percent, 165);
    }

    let _ = std::fs::remove_dir_all(&dir);
}
