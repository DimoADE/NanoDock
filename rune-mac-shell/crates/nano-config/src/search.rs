//! Persistent preferences for the built-in NanoSearch instant file search engine.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

/// Default Windows system directories excluded from NanoSearch full-volume indexing.
#[must_use]
pub fn default_nanosearch_excluded_patterns() -> Vec<String> {
    vec![
        "$Recycle.Bin".to_owned(),
        "System Volume Information".to_owned(),
        r"Windows\WinSxS".to_owned(),
        r"Windows\servicing".to_owned(),
        "$Extend".to_owned(),
    ]
}

/// Persistent preferences for the built-in NanoSearch instant file search engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NanoSearchPreferences {
    pub enabled: bool,
    pub match_pinyin_initials: bool,
    pub match_case_default: bool,
    pub match_path_default: bool,
    pub open_single_click: bool,
    pub close_on_open: bool,
    pub show_preview_pane: bool,
    pub compact_rows: bool,
    pub show_hidden_files: bool,
    pub track_run_frequency: bool,
    pub integrate_spotlight: bool,
    pub accelerate_nanofiles_search: bool,
    pub reveal_in_nanofiles: bool,
    pub prefer_ntfs_service: bool,
    pub index_removable_ntfs: bool,
    pub excluded_volumes: Vec<String>,
    pub excluded_patterns: Vec<String>,
    pub fallback_roots: Vec<String>,
    pub max_spotlight_results: u32,
}

impl Default for NanoSearchPreferences {
    fn default() -> Self {
        Self {
            enabled: true,
            match_pinyin_initials: true,
            match_case_default: false,
            match_path_default: false,
            open_single_click: false,
            close_on_open: true,
            show_preview_pane: false,
            compact_rows: true,
            show_hidden_files: false,
            track_run_frequency: true,
            integrate_spotlight: true,
            accelerate_nanofiles_search: true,
            reveal_in_nanofiles: true,
            prefer_ntfs_service: true,
            index_removable_ntfs: false,
            excluded_volumes: Vec::new(),
            excluded_patterns: default_nanosearch_excluded_patterns(),
            fallback_roots: Vec::new(),
            max_spotlight_results: 5,
        }
    }
}

impl NanoSearchPreferences {
    /// Clamps and deduplicates NanoSearch settings to valid bounds.
    pub fn normalize(&mut self) {
        self.max_spotlight_results = self.max_spotlight_results.clamp(3, 10);
        for list in [
            &mut self.excluded_volumes,
            &mut self.excluded_patterns,
            &mut self.fallback_roots,
        ] {
            let mut seen = HashSet::new();
            list.retain_mut(|item| {
                *item = item.trim().to_owned();
                !item.is_empty() && seen.insert(item.to_lowercase())
            });
        }
    }
}
