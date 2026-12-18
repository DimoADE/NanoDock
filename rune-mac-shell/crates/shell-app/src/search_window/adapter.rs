//! Type conversions between `shell-search`, `shell-ui::search`, `shell-win32`, and `shell-files`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use shell_files::fs_listing::{IndexSearchProvider, SearchOptions};
use shell_files::{FileEntry, FileKind};
use shell_search::service::{
    IndexBackendTier, SearchCategory, SearchEngine, SearchEngineConfig, SearchHit,
    SearchSortColumn,
};
use shell_ui::UiLocale;
use shell_ui::search::{
    NanoSearchCategory, NanoSearchRowItem, NanoSearchSortColumn, NanoSearchSpan, NanoSearchTier,
};
use shell_win32::NanoSearchPreferences;

/// Resolves the persistent `NSIDX01` snapshot path under `%LOCALAPPDATA%\rune-mac-shell\nanosearch\`.
pub fn default_snapshot_path() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(
        PathBuf::from(base)
            .join("rune-mac-shell")
            .join("nanosearch")
            .join("index.nsidx"),
    )
}

/// Resolves the persistent frecency JSON path under `%APPDATA%\rune-mac-shell\search-frecency.json`.
pub fn default_frecency_path() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")?;
    Some(
        PathBuf::from(base)
            .join("rune-mac-shell")
            .join("search-frecency.json"),
    )
}

/// Maps persisted `NanoSearchPreferences` into a `shell-search` engine configuration.
pub fn build_engine_config(prefs: &NanoSearchPreferences, is_headless: bool) -> SearchEngineConfig {
    SearchEngineConfig {
        prefer_ntfs_service: prefs.prefer_ntfs_service,
        index_removable_ntfs: prefs.index_removable_ntfs,
        match_pinyin_initials: prefs.match_pinyin_initials,
        match_case_default: prefs.match_case_default,
        match_path_default: prefs.match_path_default,
        show_hidden_files: prefs.show_hidden_files,
        track_run_frequency: prefs.track_run_frequency,
        excluded_volumes: prefs.excluded_volumes.clone(),
        excluded_patterns: prefs.excluded_patterns.clone(),
        fallback_roots: prefs.fallback_roots.clone(),
        snapshot_path: (!is_headless).then(default_snapshot_path).flatten(),
        frecency_path: (!is_headless).then(default_frecency_path).flatten(),
    }
}

pub(super) fn map_tier(tier: IndexBackendTier) -> NanoSearchTier {
    match tier {
        IndexBackendTier::TierANtfsService => NanoSearchTier::NtfsService,
        IndexBackendTier::TierBDirectUsn => NanoSearchTier::DirectUsn,
        IndexBackendTier::TierCPortableFallback => NanoSearchTier::PortableFallback,
    }
}

pub(super) fn map_category(cat: NanoSearchCategory) -> SearchCategory {
    match cat {
        NanoSearchCategory::All => SearchCategory::All,
        NanoSearchCategory::Folder => SearchCategory::Folder,
        NanoSearchCategory::Document => SearchCategory::Document,
        NanoSearchCategory::Picture => SearchCategory::Picture,
        NanoSearchCategory::Video => SearchCategory::Video,
        NanoSearchCategory::Audio => SearchCategory::Audio,
        NanoSearchCategory::Archive => SearchCategory::Archive,
        NanoSearchCategory::Application => SearchCategory::Application,
    }
}

pub(super) fn map_sort_column(col: NanoSearchSortColumn) -> SearchSortColumn {
    match col {
        NanoSearchSortColumn::Relevance => SearchSortColumn::Relevance,
        NanoSearchSortColumn::Name => SearchSortColumn::Name,
        NanoSearchSortColumn::Path => SearchSortColumn::Path,
        NanoSearchSortColumn::Size => SearchSortColumn::Size,
        NanoSearchSortColumn::Modified => SearchSortColumn::Modified,
    }
}

/// Formats a Unix epoch timestamp into a concise localized relative or date label.
pub(super) fn format_modified_label(epoch_secs: Option<i64>, locale: UiLocale) -> String {
    let Some(ts) = epoch_secs else {
        return "--".to_owned();
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let diff = now.saturating_sub(ts);
    let is_en = matches!(locale, UiLocale::EnUs);
    if (0..120).contains(&diff) {
        return if is_en { "Just now" } else { "刚刚" }.to_owned();
    }
    if (0..3_600).contains(&diff) {
        let mins = diff / 60;
        return if is_en {
            format!("{mins}m ago")
        } else {
            format!("{mins} 分钟前")
        };
    }
    if (0..86_400).contains(&diff) {
        let hrs = diff / 3_600;
        return if is_en {
            format!("{hrs}h ago")
        } else {
            format!("{hrs} 小时前")
        };
    }
    let (y, m, d) = unix_secs_to_ymd(ts);
    format!("{y:04}-{m:02}-{d:02}")
}

fn unix_secs_to_ymd(secs: i64) -> (i64, u32, u32) {
    // Howard Hinnant civil-from-days algorithm (UTC).
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    (year, m as u32, d as u32)
}

/// Converts `shell-search` hits into `shell-ui::search` virtualized row items.
pub(super) fn map_hits_to_rows(hits: &[SearchHit], locale: UiLocale) -> Vec<NanoSearchRowItem> {
    hits.iter()
        .map(|h| NanoSearchRowItem {
            node_id: h.node_id,
            name: h.name.clone(),
            parent_path: h.parent_path.clone(),
            full_path: h.full_path.to_string_lossy().into_owned(),
            extension: h.extension.clone(),
            is_dir: h.is_dir,
            is_hidden: h.is_hidden,
            size_bytes: h.size_bytes,
            modified_label: format_modified_label(h.modified_epoch_secs, locale),
            run_count: h.run_count,
            name_spans: h
                .name_spans
                .iter()
                .map(|sp| NanoSearchSpan::new(sp.start, sp.end))
                .collect(),
            path_spans: h
                .path_spans
                .iter()
                .map(|sp| NanoSearchSpan::new(sp.start, sp.end))
                .collect(),
            icon: None,
        })
        .collect()
}

/// Bridges NanoSearch's live `SearchEngine` into `shell-files` for millisecond subdirectory search.
pub struct NanoFilesSearchAdapter {
    engine: Arc<OnceLock<Arc<SearchEngine>>>,
    enabled: Arc<AtomicBool>,
}

impl NanoFilesSearchAdapter {
    pub fn new(engine: Arc<OnceLock<Arc<SearchEngine>>>, enabled: Arc<AtomicBool>) -> Self {
        Self { engine, enabled }
    }
}

impl IndexSearchProvider for NanoFilesSearchAdapter {
    fn search_indexed(&self, root: &Path, options: &SearchOptions) -> Option<Vec<FileEntry>> {
        if !self.enabled.load(Ordering::Acquire) {
            return None;
        }
        let hits = OnceLock::get(&self.engine)?.query_under_directory(
            root,
            &options.filter.query,
            options.max_results.max(1),
            options.max_depth.max(1),
            options.filter.show_hidden,
        )?;
        let entries = hits
            .into_iter()
            .map(|hit| {
                let kind = classify_file_kind(hit.is_dir, &hit.extension);
                let is_archive = kind == FileKind::Archive;
                let id = hit.full_path.to_string_lossy().into_owned();
                FileEntry {
                    id,
                    path: hit.full_path,
                    name: hit.name,
                    extension: hit.extension,
                    kind,
                    size_bytes: hit.size_bytes,
                    modified_unix_secs: hit.modified_epoch_secs.unwrap_or(0),
                    created_unix_secs: hit.modified_epoch_secs.unwrap_or(0),
                    is_dir: hit.is_dir,
                    is_hidden: hit.is_hidden,
                    is_system: false,
                    is_readonly: false,
                    is_archive,
                    depth: 0,
                    expanded: false,
                    has_children: hit.is_dir,
                    child_count: None,
                }
            })
            .collect();
        Some(entries)
    }
}

fn classify_file_kind(is_dir: bool, ext: &str) -> FileKind {
    if is_dir {
        return FileKind::Directory;
    }
    match ext.to_ascii_lowercase().as_str() {
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "bz2" | "zst" => FileKind::Archive,
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "svg" | "ico" | "tif" | "tiff" => {
            FileKind::Image
        }
        "mp3" | "wav" | "flac" | "aac" | "ogg" | "m4a" | "wma" | "opus" => FileKind::Audio,
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" | "flv" => FileKind::Video,
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "md" | "rtf" => {
            FileKind::Document
        }
        "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "go" | "c" | "cpp" | "h" | "hpp" | "cs"
        | "java" | "json" | "toml" | "yaml" | "yml" | "xml" | "html" | "css" | "ps1" | "sh" => {
            FileKind::Code
        }
        "exe" | "msi" | "bat" | "cmd" | "lnk" | "appx" | "msix" => FileKind::Application,
        _ => FileKind::Regular,
    }
}
