//! Background icon extraction and progressive storage analysis workers for NanoAppManager.
//!
//! Keeps initial window open instantaneous while streaming real 64x64 app icons and
//! accurate Body + Data + Cache disk usage breakdowns directly into the live UI state.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, Weak};

use rune::Pixels;
use shell_appmgr::{AppDataPath, AppId, AppRecord, AppStorageBreakdown};
use shell_win32::StraightIconRgba;

use super::controller::AppMgrWindowController;
use super::projection::{bytes_to_mb, project_data_path};

const ICON_TARGET_PX: u32 = 64;
const ICON_FIRST_FLUSH: usize = 6;
const ICON_BATCH_FLUSH: usize = 10;
const STORAGE_BATCH_FLUSH: usize = 3;

struct StorageUpdate {
    app_id: AppId,
    storage: AppStorageBreakdown,
    data_paths: Vec<AppDataPath>,
}

/// Extracts a straight-alpha `64×64` Rune `Pixels` icon for an installed application.
///
/// Resolution order:
/// 1. `display_icon_path` (from Windows Uninstall registry `DisplayIcon`)
/// 2. `executable_path`
/// 3. UWP/MSIX unplated icon or `shell:AppsFolder\<AUMID>` (via `package_family_name`)
/// 4. Best matching `.exe` inside `install_dir` (skipping uninstallers & updaters)
pub(super) fn extract_app_icon_pixels(app: &AppRecord) -> Option<Pixels> {
    if let Some(ref icon_path) = app.display_icon_path
        && let Some(px) = extract_from_file_path(icon_path)
    {
        return Some(px);
    }

    if let Some(ref exe_path) = app.executable_path
        && let Some(px) = extract_from_file_path(exe_path)
    {
        return Some(px);
    }

    if let Some(ref pfn) = app.package_family_name
        && let Some(px) = extract_uwp_icon(pfn)
    {
        return Some(px);
    }

    if let Some(ref dir) = app.install_dir
        && let Some(exe) = find_best_exe_in_dir(dir, &app.name)
        && let Some(px) = extract_from_file_path(&exe)
    {
        return Some(px);
    }

    None
}

fn extract_from_file_path(path: &Path) -> Option<Pixels> {
    if !path.exists() {
        return None;
    }
    if path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| {
            e.eq_ignore_ascii_case("png")
                || e.eq_ignore_ascii_case("jpg")
                || e.eq_ignore_ascii_case("jpeg")
                || e.eq_ignore_ascii_case("webp")
                || e.eq_ignore_ascii_case("bmp")
        })
        && let Ok(icon) = shell_win32::load_image_icon_from_path_no_shell_fallback(path, ICON_TARGET_PX)
        && let Some(px) = premultiplied_to_pixels(&icon)
    {
        return Some(px);
    }
    let icon = shell_win32::extract_icon_from_path(path, ICON_TARGET_PX).ok()?;
    premultiplied_to_pixels(&icon)
}

fn extract_uwp_icon(package_family_name: &str) -> Option<Pixels> {
    let trimmed = package_family_name.trim();
    if trimmed.is_empty() {
        return None;
    }
    let aumid = if trimmed.contains('!') {
        trimmed.to_owned()
    } else {
        format!("{trimmed}!App")
    };
    if let Some(icon) = shell_win32::extract_uwp_unplated_icon(&aumid, ICON_TARGET_PX)
        && let Some(px) = premultiplied_to_pixels(&icon)
    {
        return Some(px);
    }
    if let Ok(icon) = shell_win32::extract_icon_from_apps_folder(&aumid, ICON_TARGET_PX)
        && let Some(px) = premultiplied_to_pixels(&icon)
    {
        return Some(px);
    }
    None
}

fn premultiplied_to_pixels(icon: &shell_win32::IconRgba) -> Option<Pixels> {
    let straight = StraightIconRgba::from_premultiplied(icon);
    if straight.width == 0 || straight.height == 0 || straight.pixels.is_empty() {
        return None;
    }
    Some(Pixels::from_rgba(straight.width, straight.height, straight.pixels))
}

/// Scans `install_dir` (and one shallow subdirectory level such as `bin/` or `app-*/`) for a
/// representative application executable, skipping uninstallers and crash reporters.
fn find_best_exe_in_dir(dir: &Path, app_name: &str) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    collect_exes_shallow(dir, 0, &mut candidates);
    if candidates.is_empty() {
        return None;
    }

    let name_lower = app_name.to_ascii_lowercase();
    let name_tokens: Vec<&str> = name_lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.len() >= 2)
        .collect();

    candidates.sort_by(|a, b| {
        let sa = score_exe_candidate(a, &name_tokens);
        let sb = score_exe_candidate(b, &name_tokens);
        sb.cmp(&sa)
    });

    candidates.into_iter().next()
}

fn collect_exes_shallow(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut subdirs = Vec::new();
    for entry in entries.flatten().take(96) {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_file() {
            if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
                && !is_helper_or_uninstaller_exe(&path)
            {
                out.push(path);
            }
        } else if ft.is_dir() && depth == 0 && subdirs.len() < 8 {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if name == "bin"
                || name == "application"
                || name.starts_with("app-")
                || name.chars().next().is_some_and(|c| c.is_ascii_digit())
            {
                subdirs.push(path);
            }
        }
    }
    if out.is_empty() {
        for sub in subdirs {
            collect_exes_shallow(&sub, depth + 1, out);
        }
    }
}

fn is_helper_or_uninstaller_exe(path: &Path) -> bool {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    stem.starts_with("unins")
        || stem.contains("uninstall")
        || stem.contains("crash")
        || stem.contains("updater")
        || stem == "update"
        || stem == "setup"
        || stem == "elevate"
}

fn score_exe_candidate(path: &Path, name_tokens: &[&str]) -> i32 {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mut score = 0i32;
    for tok in name_tokens {
        if stem == *tok {
            score += 40;
        } else if stem.contains(tok) {
            score += 18;
        }
    }
    if let Ok(meta) = fs::metadata(path)
        && meta.len() >= 256 * 1024
    {
        score += 5;
    }
    score
}

/// Spawns a background thread that extracts real app icons and streams them into the UI in batches.
pub(super) fn spawn_icon_enrichment(
    weak: Weak<Mutex<AppMgrWindowController>>,
    apps: Vec<AppRecord>,
    generation: u64,
) {
    let _ = std::thread::Builder::new()
        .name("nanoappmgr-icons".into())
        .spawn(move || {
            let mut batch: Vec<(AppId, Pixels)> = Vec::new();
            let mut flushed_first = false;

            for app in apps {
                if !is_generation_current(&weak, generation) {
                    return;
                }
                if let Some(px) = extract_app_icon_pixels(&app) {
                    batch.push((app.id, px));
                    let threshold = if flushed_first {
                        ICON_BATCH_FLUSH
                    } else {
                        ICON_FIRST_FLUSH
                    };
                    if batch.len() >= threshold {
                        flush_icon_batch(&weak, generation, std::mem::take(&mut batch));
                        flushed_first = true;
                    }
                }
            }

            if !batch.is_empty() && is_generation_current(&weak, generation) {
                flush_icon_batch(&weak, generation, batch);
            }
        });
}

fn flush_icon_batch(
    weak: &Weak<Mutex<AppMgrWindowController>>,
    generation: u64,
    batch: Vec<(AppId, Pixels)>,
) {
    let Some(arc) = weak.upgrade() else { return };
    let Ok(mut ctrl) = arc.lock() else { return };
    if ctrl.cache.enrich_gen != generation {
        return;
    }
    for (id, px) in &batch {
        ctrl.cache.icons.insert(id.clone(), px.clone());
    }
    ctrl.handle.update(move |state, _| {
        for (id, px) in batch {
            if let Some(entry) = state.apps.iter_mut().find(|a| a.id == id) {
                entry.icon_pixels = Some(px);
            }
        }
    });
}

/// Spawns a background thread that computes real Body + Data + Cache disk usage for every app,
/// prioritizing the currently selected app first and streaming batches into the UI.
pub(super) fn spawn_storage_enrichment(
    weak: Weak<Mutex<AppMgrWindowController>>,
    mut apps: Vec<AppRecord>,
    priority_app_id: Option<String>,
    generation: u64,
) {
    let _ = std::thread::Builder::new()
        .name("nanoappmgr-storage".into())
        .spawn(move || {
            // Order: selected app first, then largest known apps first so visible top rows populate first.
            apps.sort_by(|a, b| {
                let a_prio = priority_app_id.as_deref() == Some(a.id.as_str());
                let b_prio = priority_app_id.as_deref() == Some(b.id.as_str());
                b_prio
                    .cmp(&a_prio)
                    .then_with(|| b.storage.total_bytes().cmp(&a.storage.total_bytes()))
            });

            let mut batch: Vec<StorageUpdate> = Vec::new();
            for (idx, app) in apps.into_iter().enumerate() {
                if !is_generation_current(&weak, generation) {
                    return;
                }
                if is_storage_already_analyzed(&weak, &app.id) {
                    continue;
                }
                let (storage, data_paths) = shell_appmgr::data_mgr::analyze_app_storage(&app);
                batch.push(StorageUpdate {
                    app_id: app.id,
                    storage,
                    data_paths,
                });

                // Flush the priority (selected) app immediately; batch the rest for smooth UI updates.
                if idx == 0 || batch.len() >= STORAGE_BATCH_FLUSH {
                    flush_storage_batch(&weak, generation, std::mem::take(&mut batch));
                }
            }

            if !batch.is_empty() && is_generation_current(&weak, generation) {
                flush_storage_batch(&weak, generation, batch);
            }
        });
}

/// Immediately computes real Body + Data + Cache storage for a newly selected application.
pub(super) fn spawn_priority_storage_for_app(
    weak: Weak<Mutex<AppMgrWindowController>>,
    app: AppRecord,
    generation: u64,
) {
    let _ = std::thread::Builder::new()
        .name("nanoappmgr-storage-sel".into())
        .spawn(move || {
            if !is_generation_current(&weak, generation) {
                return;
            }
            let (storage, data_paths) = shell_appmgr::data_mgr::analyze_app_storage(&app);
            flush_storage_batch(
                &weak,
                generation,
                vec![StorageUpdate {
                    app_id: app.id,
                    storage,
                    data_paths,
                }],
            );
        });
}

fn flush_storage_batch(
    weak: &Weak<Mutex<AppMgrWindowController>>,
    generation: u64,
    batch: Vec<StorageUpdate>,
) {
    let Some(arc) = weak.upgrade() else { return };
    let Ok(mut ctrl) = arc.lock() else { return };
    if ctrl.cache.enrich_gen != generation {
        return;
    }

    let mut ui_updates = Vec::with_capacity(batch.len());
    for upd in batch {
        ctrl.cache.storage_analyzed.insert(upd.app_id.clone());
        if let Some(rec) = ctrl.cache.apps.iter_mut().find(|a| a.id == upd.app_id) {
            rec.storage = upd.storage;
            rec.data_paths = upd.data_paths.clone();
        }
        let ui_paths: Vec<shell_ui::app_manager::AppDataPath> =
            upd.data_paths.iter().map(project_data_path).collect();
        ui_updates.push((
            upd.app_id,
            bytes_to_mb(upd.storage.program_bytes),
            bytes_to_mb(upd.storage.user_data_bytes),
            bytes_to_mb(upd.storage.cache_bytes),
            ui_paths,
        ));
    }

    ctrl.handle.update(move |state, _| {
        for (id, app_mb, data_mb, cache_mb, data_paths) in ui_updates {
            if let Some(entry) = state.apps.iter_mut().find(|a| a.id == id) {
                entry.app_mb = app_mb;
                entry.data_mb = data_mb;
                entry.cache_mb = cache_mb;
                entry.data_paths = data_paths;
            }
        }
    });
}

fn is_generation_current(weak: &Weak<Mutex<AppMgrWindowController>>, generation: u64) -> bool {
    let Some(arc) = weak.upgrade() else { return false };
    let Ok(ctrl) = arc.lock() else { return false };
    ctrl.cache.enrich_gen == generation
}

fn is_storage_already_analyzed(weak: &Weak<Mutex<AppMgrWindowController>>, app_id: &str) -> bool {
    let Some(arc) = weak.upgrade() else { return true };
    let Ok(ctrl) = arc.lock() else { return true };
    ctrl.cache.storage_analyzed.contains(app_id)
}
