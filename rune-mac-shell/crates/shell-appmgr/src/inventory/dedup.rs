//! Pure multi-source application deduplication, filtering, and sorting engine.
//!
//! Merges overlapping Registry, MSI, AppX, and Portable entries while preserving the richest
//! uninstaller commands, executable paths, and health metadata.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::path::Path;

use crate::inventory::registry::is_generic_root_dir;
use crate::model::{AppFilterKind, AppId, AppKind, AppRecord, AppSortField};

/// Normalizes an application display name into a comparison key by lowercasing, stripping common
/// architecture/edition suffixes, and removing punctuation/whitespace.
pub fn normalize_app_key(name: &str) -> String {
    let mut lower = name.trim().to_ascii_lowercase();
    for noise in [
        "(64-bit)",
        "(32-bit)",
        "(x64)",
        "(x86)",
        "(arm64)",
        " 64-bit",
        " 32-bit",
        " x64",
        " x86",
    ] {
        if let Some(stripped) = lower.strip_suffix(noise) {
            lower = stripped.trim_end().to_owned();
        }
    }
    lower
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '-' | '_' | '.' | '®' | '™' | '©' | ',' | ':'))
        .collect()
}

fn normalize_publisher(publisher: &str) -> String {
    let mut lower = publisher.trim().to_ascii_lowercase();
    for suffix in [
        " corporation",
        " corp.",
        " corp",
        " inc.",
        " inc",
        " llc",
        " ltd.",
        " ltd",
        " gmbh",
        " co., ltd.",
    ] {
        if let Some(stripped) = lower.strip_suffix(suffix) {
            lower = stripped.trim_end().to_owned();
        }
    }
    lower
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '-' | '_' | '.' | ',' | '®' | '™'))
        .collect()
}

fn normalize_path(path: Option<&Path>) -> Option<String> {
    let p = path?;
    let s = p
        .to_string_lossy()
        .trim()
        .trim_end_matches(['\\', '/'])
        .replace('/', "\\")
        .to_ascii_lowercase();
    (!s.is_empty()).then_some(s)
}

fn normalize_non_generic_dir(path: Option<&Path>) -> Option<String> {
    let p = path?;
    if is_generic_root_dir(p) {
        return None;
    }
    normalize_path(Some(p))
}

/// Deduplicates and merges multi-source [`AppRecord`] items into a canonical list.
pub fn deduplicate_apps(records: Vec<AppRecord>) -> Vec<AppRecord> {
    let mut merged: Vec<AppRecord> = Vec::with_capacity(records.len());
    for candidate in records {
        if let Some(existing_idx) = find_duplicate_index(&merged, &candidate) {
            let existing = std::mem::take(&mut merged[existing_idx]);
            merged[existing_idx] = merge_two_records(existing, candidate);
        } else {
            merged.push(candidate);
        }
    }
    merged
}

fn find_duplicate_index(existing: &[AppRecord], cand: &AppRecord) -> Option<usize> {
    let cand_name = normalize_app_key(&cand.name);
    let cand_pub = normalize_publisher(&cand.publisher);
    let cand_dir = normalize_non_generic_dir(cand.install_dir.as_deref());
    let cand_exe = normalize_path(cand.executable_path.as_deref());
    let cand_pkg = cand
        .package_family_name
        .as_deref()
        .map(str::to_ascii_lowercase);

    existing.iter().position(|item| {
        if let (Some(a), Some(b)) = (
            item.package_family_name
                .as_deref()
                .map(str::to_ascii_lowercase),
            cand_pkg.as_deref(),
        ) && a == b
        {
            return true;
        }

        let item_exe = normalize_path(item.executable_path.as_deref());
        if let (Some(a), Some(b)) = (item_exe.as_deref(), cand_exe.as_deref())
            && a == b
        {
            return true;
        }

        let item_dir = normalize_non_generic_dir(item.install_dir.as_deref());
        let same_dir = matches!(
            (item_dir.as_deref(), cand_dir.as_deref()),
            (Some(a), Some(b)) if a == b
        );
        if same_dir && (item.kind == AppKind::Portable || cand.kind == AppKind::Portable) {
            return true;
        }

        let item_name = normalize_app_key(&item.name);
        if !item_name.is_empty() && item_name == cand_name {
            if same_dir {
                return true;
            }
            let item_pub = normalize_publisher(&item.publisher);
            let pub_compatible = item_pub == cand_pub || item_pub.is_empty() || cand_pub.is_empty();
            let dir_compatible = item_dir.is_none() || cand_dir.is_none();
            if pub_compatible && (dir_compatible || !item_pub.is_empty()) {
                return true;
            }
        }
        false
    })
}

fn record_rank(rec: &AppRecord) -> (u8, u8, u8, u8) {
    let kind_score = match rec.kind {
        AppKind::Msi => 5,
        AppKind::Win32Registry => 4,
        AppKind::AppxStore => 3,
        AppKind::Portable => 2,
        AppKind::Broken => 1,
    };
    let uninstall_score = u8::from(rec.uninstall_command.is_some())
        + u8::from(rec.quiet_uninstall_command.is_some());
    let path_score =
        u8::from(rec.install_dir.is_some()) + u8::from(rec.executable_path.is_some());
    let meta_score = u8::from(!rec.publisher.is_empty()) + u8::from(!rec.version.is_empty());
    (kind_score, uninstall_score, path_score, meta_score)
}

fn merge_two_records(a: AppRecord, b: AppRecord) -> AppRecord {
    let (mut primary, secondary) = if record_rank(&a) >= record_rank(&b) {
        (a, b)
    } else {
        (b, a)
    };

    if primary.publisher.is_empty() {
        primary.publisher = secondary.publisher;
    }
    if primary.version.is_empty() {
        primary.version = secondary.version;
    }
    if primary.registry_key_path.is_none() {
        primary.registry_key_path = secondary.registry_key_path;
    }
    if primary.package_full_name.is_none() {
        primary.package_full_name = secondary.package_full_name;
    }
    if primary.package_family_name.is_none() {
        primary.package_family_name = secondary.package_family_name;
    }
    if primary.install_dir.is_none() {
        primary.install_dir = secondary.install_dir;
    }
    if primary.executable_path.is_none() {
        primary.executable_path = secondary.executable_path;
    }
    if primary.display_icon_path.is_none() {
        primary.display_icon_path = secondary.display_icon_path;
    }
    if primary.uninstall_command.is_none() {
        primary.uninstall_command = secondary.uninstall_command;
    }
    if primary.quiet_uninstall_command.is_none() {
        primary.quiet_uninstall_command = secondary.quiet_uninstall_command;
    }
    if primary.install_date.is_none() {
        primary.install_date = secondary.install_date;
    }
    if primary.migrated_to.is_none() {
        primary.migrated_to = secondary.migrated_to;
    }

    primary.is_system_component = primary.is_system_component && secondary.is_system_component;
    primary.storage.program_bytes = primary
        .storage
        .program_bytes
        .max(secondary.storage.program_bytes);
    primary.storage.user_data_bytes = primary
        .storage
        .user_data_bytes
        .max(secondary.storage.user_data_bytes);
    primary.storage.cache_bytes = primary
        .storage
        .cache_bytes
        .max(secondary.storage.cache_bytes);

    let mut seen_paths: HashSet<String> = primary
        .data_paths
        .iter()
        .filter_map(|dp| normalize_path(Some(&dp.path)))
        .collect();
    for dp in secondary.data_paths {
        if let Some(norm) = normalize_path(Some(&dp.path))
            && seen_paths.insert(norm)
        {
            primary.data_paths.push(dp);
        }
    }

    primary.health.broken_install = primary.health.broken_install && secondary.health.broken_install;
    primary.health.firewall_blocked |= secondary.health.firewall_blocked;
    primary.health.live_privacy_access |= secondary.health.live_privacy_access;
    primary.health.large_cache |= secondary.health.large_cache;
    primary.health.migrated |= secondary.health.migrated;
    primary
}

/// Filters installed applications by [`AppFilterKind`] and free-text `query`.
///
/// Supports all 5 canonical filter modes (`All`, `Running`, `Large`, `Startup`, `NeedsAttention`).
pub fn filter_apps(
    apps: &[AppRecord],
    filter: AppFilterKind,
    query: &str,
    running_app_ids: &HashSet<AppId>,
    startup_app_ids: &HashSet<AppId>,
) -> Vec<AppRecord> {
    let q = query.trim().to_ascii_lowercase();
    apps.iter()
        .filter(|app| matches_filter(app, filter, running_app_ids, startup_app_ids))
        .filter(|app| q.is_empty() || matches_query(app, &q))
        .cloned()
        .collect()
}

fn matches_filter(
    app: &AppRecord,
    filter: AppFilterKind,
    running_app_ids: &HashSet<AppId>,
    startup_app_ids: &HashSet<AppId>,
) -> bool {
    match filter {
        AppFilterKind::All => true,
        AppFilterKind::Running => running_app_ids.contains(&app.id),
        AppFilterKind::Large => app.is_large(),
        AppFilterKind::Startup => startup_app_ids.contains(&app.id),
        AppFilterKind::NeedsAttention => app.health.needs_attention() || app.kind == AppKind::Broken,
    }
}

fn matches_query(app: &AppRecord, q_lower: &str) -> bool {
    app.name.to_ascii_lowercase().contains(q_lower)
        || app.publisher.to_ascii_lowercase().contains(q_lower)
        || app.version.to_ascii_lowercase().contains(q_lower)
        || app
            .package_family_name
            .as_deref()
            .is_some_and(|p| p.to_ascii_lowercase().contains(q_lower))
        || app
            .install_dir
            .as_deref()
            .is_some_and(|p| p.to_string_lossy().to_ascii_lowercase().contains(q_lower))
        || app
            .executable_path
            .as_deref()
            .is_some_and(|p| p.to_string_lossy().to_ascii_lowercase().contains(q_lower))
}

/// Sorts an application slice in place according to [`AppSortField`].
pub fn sort_apps(apps: &mut [AppRecord], sort: AppSortField) {
    apps.sort_by(|a, b| match sort {
        AppSortField::SizeDesc => b
            .total_bytes()
            .cmp(&a.total_bytes())
            .then_with(|| cmp_name_id(a, b)),
        AppSortField::CacheDesc => b
            .storage
            .cache_bytes
            .cmp(&a.storage.cache_bytes)
            .then_with(|| b.total_bytes().cmp(&a.total_bytes()))
            .then_with(|| cmp_name_id(a, b)),
        AppSortField::NameAsc => cmp_name_id(a, b),
        AppSortField::InstallDateDesc => compare_install_dates_desc(
            a.install_date.as_deref(),
            b.install_date.as_deref(),
        )
        .then_with(|| cmp_name_id(a, b)),
    });
}

fn cmp_name_id(a: &AppRecord, b: &AppRecord) -> Ordering {
    a.name
        .to_ascii_lowercase()
        .cmp(&b.name.to_ascii_lowercase())
        .then_with(|| a.id.cmp(&b.id))
}

fn compare_install_dates_desc(a: Option<&str>, b: Option<&str>) -> Ordering {
    let norm_a = a.map(extract_date_key).filter(|s| !s.is_empty());
    let norm_b = b.map(extract_date_key).filter(|s| !s.is_empty());
    match (norm_a, norm_b) {
        (Some(da), Some(db)) => db.cmp(&da),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn extract_date_key(raw: &str) -> String {
    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    if digits.len() >= 8 {
        digits.get(..8).unwrap_or(&digits).to_owned()
    } else {
        raw.trim().to_owned()
    }
}
