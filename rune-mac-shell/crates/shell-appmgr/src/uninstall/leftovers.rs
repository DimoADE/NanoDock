//! Two-stage leftover scanner and confidence scorer across filesystem, shortcuts, and HKCU registry.
//!
//! Uses `windows_registry` exclusively (zero raw `Reg*W` APIs) and delegates protected path checks
//! to `path_guard`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use windows_registry::CURRENT_USER;

use crate::model::{AppRecord, LeftoverConfidence, LeftoverItem, LeftoverKind};
use crate::uninstall::path_guard::{
    is_protected_system_path, is_shared_framework_path, normalize_token, normalize_windows_path,
};

const MAX_DIR_SIZE_DEPTH: usize = 6;
const MAX_DIR_SIZE_ENTRIES: usize = 8_192;
const MAX_SHORTCUT_DEPTH: usize = 3;

/// Raw leftover candidate collected prior to two-stage classification and scoring.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftoverCandidate {
    pub kind: LeftoverKind,
    pub path: String,
    pub size_bytes: u64,
    pub is_install_dir: bool,
}

fn extract_leaf_name(path: &str, kind: LeftoverKind) -> String {
    let trimmed = path.trim_end_matches(['\\', '/']);
    let leaf = trimmed.rsplit(['\\', '/']).next().unwrap_or(trimmed);
    if kind == LeftoverKind::Shortcut {
        leaf.strip_suffix(".lnk")
            .or_else(|| leaf.strip_suffix(".LNK"))
            .unwrap_or(leaf)
            .to_owned()
    } else {
        leaf.to_owned()
    }
}

/// Two-stage leftover confidence scorer.
///
/// Returns `(confidence, default_selected, auto_skipped, reason)`:
/// - `High` -> `default_selected = true, auto_skipped = false`
/// - `Medium` -> `default_selected = false, auto_skipped = false`
/// - `Low` -> `default_selected = false, auto_skipped = true`
pub fn score_leftover_candidate(
    app: &AppRecord,
    candidate_path: &str,
    kind: LeftoverKind,
    is_install_dir: bool,
) -> (LeftoverConfidence, bool, bool, String) {
    let is_fs = matches!(
        kind,
        LeftoverKind::Directory | LeftoverKind::File | LeftoverKind::Shortcut
    );
    if is_fs && is_protected_system_path(Path::new(candidate_path)) {
        return (
            LeftoverConfidence::Low,
            false,
            true,
            "Protected Windows system path — automatically skipped".into(),
        );
    }

    let path_lower = candidate_path.replace('/', r"\").to_ascii_lowercase();
    let app_norm = normalize_token(&app.name);
    let pub_norm = normalize_token(&app.publisher);
    let leaf = extract_leaf_name(candidate_path, kind);
    let leaf_norm = normalize_token(&leaf);

    if is_shared_framework_path(&path_lower, &app_norm) {
        return (
            LeftoverConfidence::Low,
            false,
            true,
            "Shared runtime or framework directory — automatically protected".into(),
        );
    }

    if is_install_dir {
        return (
            LeftoverConfidence::High,
            true,
            false,
            "Original application installation directory".into(),
        );
    }

    if kind == LeftoverKind::RegistryKey {
        return score_registry_candidate(app, &path_lower, &leaf_norm, &app_norm, &pub_norm);
    }

    let in_documents = path_lower.contains(r"\documents\");
    let exact_app_match = !app_norm.is_empty() && leaf_norm == app_norm;
    let exact_pfn_match = app
        .package_family_name
        .as_deref()
        .map(normalize_token)
        .filter(|s| !s.is_empty())
        .is_some_and(|pfn| leaf_norm == pfn);
    let matches_known_data_path = app.data_paths.iter().any(|dp| {
        normalize_windows_path(&dp.path) == normalize_windows_path(Path::new(candidate_path))
    });

    if (exact_app_match || exact_pfn_match || matches_known_data_path) && !in_documents {
        let reason = if kind == LeftoverKind::Shortcut {
            "Exact application shortcut match".into()
        } else {
            "Exact application data directory match".into()
        };
        return (LeftoverConfidence::High, true, false, reason);
    }

    if in_documents && (exact_app_match || (!app_norm.is_empty() && leaf_norm.contains(&app_norm))) {
        return (
            LeftoverConfidence::Medium,
            false,
            false,
            "User Documents folder match — verify before removing".into(),
        );
    }

    let fuzzy_app_match = app_norm.len() >= 4
        && (leaf_norm.contains(&app_norm) || app_norm.contains(&leaf_norm) && leaf_norm.len() >= 4);
    let publisher_match = pub_norm.len() >= 4
        && (leaf_norm == pub_norm
            || path_lower.contains(&format!(r"\{}\", app.publisher.to_ascii_lowercase())));

    if fuzzy_app_match || publisher_match {
        return (
            LeftoverConfidence::Medium,
            false,
            false,
            "Fuzzy publisher or alias directory match".into(),
        );
    }

    (
        LeftoverConfidence::Low,
        false,
        true,
        "Low relevance path — automatically skipped for safety".into(),
    )
}

fn score_registry_candidate(
    app: &AppRecord,
    path_lower: &str,
    leaf_norm: &str,
    app_norm: &str,
    pub_norm: &str,
) -> (LeftoverConfidence, bool, bool, String) {
    let matches_app_key = app
        .registry_key_path
        .as_deref()
        .is_some_and(|k| k.replace('/', r"\").eq_ignore_ascii_case(path_lower));
    if matches_app_key || (!app_norm.is_empty() && leaf_norm == app_norm) {
        return (
            LeftoverConfidence::High,
            true,
            false,
            "Exact application HKCU registry key".into(),
        );
    }
    if !pub_norm.is_empty() && leaf_norm == pub_norm {
        return (
            LeftoverConfidence::Medium,
            false,
            false,
            "Publisher registry key — may be shared with other apps".into(),
        );
    }
    (
        LeftoverConfidence::Low,
        false,
        true,
        "Low relevance registry key — automatically skipped".into(),
    )
}

/// Pure two-stage classifier converting raw [`LeftoverCandidate`]s into scored, deduplicated,
/// sorted [`LeftoverItem`]s.
pub fn classify_leftover_candidates(
    app: &AppRecord,
    candidates: Vec<LeftoverCandidate>,
) -> Vec<LeftoverItem> {
    let mut seen = HashSet::new();
    let mut items = Vec::new();

    for (idx, cand) in candidates.into_iter().enumerate() {
        let dedup_key = format!(
            "{:?}|{}",
            cand.kind,
            cand.path.trim().replace('/', r"\").to_ascii_lowercase()
        );
        if !seen.insert(dedup_key) {
            continue;
        }
        let (confidence, default_selected, auto_skipped, reason) =
            score_leftover_candidate(app, &cand.path, cand.kind, cand.is_install_dir);

        items.push(LeftoverItem {
            id: format!("leftover_{idx}"),
            kind: cand.kind,
            path: cand.path,
            size_bytes: cand.size_bytes,
            confidence,
            reason,
            default_selected,
            auto_skipped,
        });
    }

    items.sort_by(|a, b| {
        b.confidence
            .cmp(&a.confidence)
            .then_with(|| b.size_bytes.cmp(&a.size_bytes))
            .then_with(|| a.path.cmp(&b.path))
    });
    items
}

/// Scans standard filesystem, shortcut, and HKCU registry locations for leftovers of `app`.
pub fn scan_leftovers(app: &AppRecord) -> Vec<LeftoverItem> {
    let mut candidates = Vec::new();

    if let Some(ref install_dir) = app.install_dir
        && install_dir.exists()
        && !is_protected_system_path(install_dir)
    {
        candidates.push(LeftoverCandidate {
            kind: LeftoverKind::Directory,
            path: install_dir.to_string_lossy().into_owned(),
            size_bytes: compute_path_size_bounded(install_dir),
            is_install_dir: true,
        });
    }

    for dp in &app.data_paths {
        if dp.path.exists() && !is_protected_system_path(&dp.path) {
            candidates.push(LeftoverCandidate {
                kind: if dp.path.is_dir() {
                    LeftoverKind::Directory
                } else {
                    LeftoverKind::File
                },
                path: dp.path.to_string_lossy().into_owned(),
                size_bytes: if dp.size_bytes > 0 {
                    dp.size_bytes
                } else {
                    compute_path_size_bounded(&dp.path)
                },
                is_install_dir: false,
            });
        }
    }

    collect_standard_app_dirs(app, &mut candidates);
    collect_shortcut_leftovers(app, &mut candidates);
    collect_hkcu_registry_leftovers(app, &mut candidates);

    classify_leftover_candidates(app, candidates)
}

fn collect_standard_app_dirs(app: &AppRecord, out: &mut Vec<LeftoverCandidate>) {
    let app_name = app.name.trim();
    if app_name.is_empty() {
        return;
    }
    let publisher = app.publisher.trim();
    let bases = [
        std::env::var_os("APPDATA").map(PathBuf::from),
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from),
        std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("Temp")),
        std::env::var_os("PROGRAMDATA").map(PathBuf::from),
    ];

    for base in bases.into_iter().flatten() {
        let direct = base.join(app_name);
        push_existing_dir(&direct, out);
        if !publisher.is_empty() && !publisher.eq_ignore_ascii_case(app_name) {
            let nested = base.join(publisher).join(app_name);
            push_existing_dir(&nested, out);
        }
    }
}

fn push_existing_dir(path: &Path, out: &mut Vec<LeftoverCandidate>) {
    if path.exists() && !is_protected_system_path(path) {
        out.push(LeftoverCandidate {
            kind: if path.is_dir() {
                LeftoverKind::Directory
            } else {
                LeftoverKind::File
            },
            path: path.to_string_lossy().into_owned(),
            size_bytes: compute_path_size_bounded(path),
            is_install_dir: false,
        });
    }
}

fn collect_shortcut_leftovers(app: &AppRecord, out: &mut Vec<LeftoverCandidate>) {
    let app_norm = normalize_token(&app.name);
    if app_norm.len() < 3 {
        return;
    }
    let dirs = [
        std::env::var_os("APPDATA")
            .map(|p| PathBuf::from(p).join(r"Microsoft\Windows\Start Menu\Programs")),
        std::env::var_os("PROGRAMDATA")
            .map(|p| PathBuf::from(p).join(r"Microsoft\Windows\Start Menu\Programs")),
        std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("Desktop")),
    ];
    for dir in dirs.into_iter().flatten() {
        scan_shortcuts_in_dir(&dir, 0, &app_norm, out);
    }
}

fn scan_shortcuts_in_dir(
    dir: &Path,
    depth: usize,
    app_norm: &str,
    out: &mut Vec<LeftoverCandidate>,
) {
    if depth > MAX_SHORTCUT_DEPTH || !dir.is_dir() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            scan_shortcuts_in_dir(&path, depth + 1, app_norm, out);
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("lnk"))
        {
            let stem_norm = path
                .file_stem()
                .and_then(|s| s.to_str())
                .map(normalize_token)
                .unwrap_or_default();
            if stem_norm == app_norm && !is_protected_system_path(&path) {
                out.push(LeftoverCandidate {
                    kind: LeftoverKind::Shortcut,
                    path: path.to_string_lossy().into_owned(),
                    size_bytes: meta.len(),
                    is_install_dir: false,
                });
            }
        }
    }
}

fn collect_hkcu_registry_leftovers(app: &AppRecord, out: &mut Vec<LeftoverCandidate>) {
    let app_name = app.name.trim();
    if app_name.is_empty() {
        return;
    }
    let mut subkeys = vec![format!(r"Software\{app_name}")];
    let publisher = app.publisher.trim();
    if !publisher.is_empty() && !publisher.eq_ignore_ascii_case(app_name) {
        subkeys.push(format!(r"Software\{publisher}\{app_name}"));
    }

    for subkey in subkeys {
        if CURRENT_USER.open(&subkey).is_ok() {
            out.push(LeftoverCandidate {
                kind: LeftoverKind::RegistryKey,
                path: format!(r"HKEY_CURRENT_USER\{subkey}"),
                size_bytes: 0,
                is_install_dir: false,
            });
        }
    }
}

pub(crate) fn compute_path_size_bounded(path: &Path) -> u64 {
    let mut visited = 0usize;
    compute_size_inner(path, 0, &mut visited)
}

fn compute_size_inner(path: &Path, depth: usize, visited: &mut usize) -> u64 {
    if depth > MAX_DIR_SIZE_DEPTH || *visited >= MAX_DIR_SIZE_ENTRIES {
        return 0;
    }
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.file_type().is_symlink() {
        return 0;
    }
    *visited += 1;
    if meta.is_file() {
        return meta.len();
    }
    if !meta.is_dir() {
        return 0;
    }
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.flatten() {
        if *visited >= MAX_DIR_SIZE_ENTRIES {
            break;
        }
        total = total.saturating_add(compute_size_inner(&entry.path(), depth + 1, visited));
    }
    total
}
