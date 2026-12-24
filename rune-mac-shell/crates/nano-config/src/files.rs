//! Persistent NanoFiles (built-in file manager) preferences.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

/// Maximum number of editable "New File" menu templates kept in [`NanoFilesPreferences`].
pub const MAX_NEW_FILE_TEMPLATES: usize = 24;

/// Maximum number of user-created custom sidebar groups kept in [`NanoFilesPreferences`].
pub const MAX_CUSTOM_SIDEBAR_GROUPS: usize = 16;

const fn default_true() -> bool {
    true
}

/// Editable "New File" menu template entry stored in [`NanoFilesPreferences`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NanoFilesNewItemTemplate {
    pub label: String,
    /// File extension without a leading dot (e.g. `"txt"`, `"md"`, `"json"`, `"ps1"`).
    pub extension: String,
}

/// User-created custom sidebar folder group stored in [`NanoFilesPreferences`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NanoFilesSidebarGroup {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub paths: Vec<String>,
}

/// Default "New File" menu templates for NanoFiles.
#[must_use]
pub fn default_new_file_templates() -> Vec<NanoFilesNewItemTemplate> {
    vec![
        NanoFilesNewItemTemplate {
            label: "文本文档".into(),
            extension: "txt".into(),
        },
        NanoFilesNewItemTemplate {
            label: "Markdown 文档".into(),
            extension: "md".into(),
        },
        NanoFilesNewItemTemplate {
            label: "JSON 文件".into(),
            extension: "json".into(),
        },
        NanoFilesNewItemTemplate {
            label: "PowerShell 脚本".into(),
            extension: "ps1".into(),
        },
    ]
}

/// Persistent NanoFiles (built-in file manager) preferences stored under `Preferences::files`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NanoFilesPreferences {
    // General & View
    /// Master switch enabling the built-in NanoFiles file manager (`true`).
    pub enabled: bool,
    /// New window location: Home, profile, Downloads, or Documents.
    pub startup_location: u32,
    /// Show the Cloud section when sync roots are available.
    pub show_cloud: bool,
    /// Default directory view mode: `0` = List, `1` = Grid, `2` = Columns (`0..=2`, default `0`).
    pub default_view: u32,
    /// Default sort column: `0` = Name, `1` = Modified Date, `2` = Size, `3` = Kind (`0..=3`, default `1`).
    pub default_sort: u32,
    /// Keep folders pinned above files regardless of sort column (`true`).
    pub folders_first: bool,
    /// Show hidden files and dot-prefixed entries (`false`).
    pub show_hidden_files: bool,
    /// Always display file name extensions (`true`).
    pub show_extensions: bool,
    /// Display selection checkboxes alongside file names.
    pub item_checkboxes: bool,
    /// Include the five most frequently visited recent directories above bookmarks.
    pub show_quick_access: bool,
    /// Newest first, bounded to the last 64 successful directory visits.
    pub recent_directories: Vec<String>,
    /// Show the top Drop Shelf card in the sidebar (`true`).
    pub show_drop_shelf: bool,
    /// Show the Bookmarks / Favorites section in the sidebar (`true`).
    #[serde(default = "default_true")]
    pub show_bookmarks_section: bool,
    /// Show the Locations / Drives section in the sidebar (`true`).
    #[serde(default = "default_true")]
    pub show_locations_section: bool,
    /// Prompt for confirmation before ejecting a removable disk (`true`).
    #[serde(default = "default_true")]
    pub confirm_eject_disk: bool,
    /// Place the sidebar on the right edge instead of the left (`false`).
    #[serde(default)]
    pub sidebar_on_right: bool,
    /// Collapse the sidebar to give full width to the file workspace (`false`).
    #[serde(default)]
    pub sidebar_collapsed: bool,
    /// User-created custom sidebar folder groups (cleaned, deduplicated by `id`, capped at 16).
    #[serde(default)]
    pub custom_sidebar_groups: Vec<NanoFilesSidebarGroup>,
    /// Show breadcrumbs in the editable toolbar path field (`true`).
    pub show_path_bar: bool,
    /// Double-click to open items (`true`); when `false`, single-click opens.
    pub double_click_open: bool,
    /// Use compact list row height (`false`).
    pub compact_rows: bool,
    // Browsing & Preview
    /// Enable Spacebar Quick Look preview overlay (`true`).
    pub quick_look_enabled: bool,
    /// Browse archives (ZIP/7z/TAR/ISO) directly as virtual folders (`true`).
    pub browse_archives_as_folders: bool,
    /// Automatically compute recursive subfolder sizes (`false`).
    pub calculate_folder_sizes: bool,
    /// Prompt for confirmation before permanent deletion (`true`).
    pub confirm_permanent_delete: bool,
    /// Render image thumbnails in list and grid views (`true`).
    pub show_thumbnails: bool,
    /// Preferred terminal: `0` = Windows Terminal, `1` = PowerShell, `2` = CMD (`0..=2`, default `0`).
    pub default_terminal: u32,
    // System & Integration
    /// Route clicks on the Dock Finder icon to NanoFiles (`true`).
    pub intercept_dock_finder: bool,
    /// Route the radial quick-menu Explorer item to NanoFiles (`true`).
    pub intercept_radial_explorer: bool,
    /// Reversible `Win+E` shortcut interception.
    pub intercept_win_e: bool,
    /// Route the current user's Directory and Drive shell verbs while NanoDock runs.
    pub default_file_manager: bool,
    pub intercept_external_folders: bool,
    pub intercept_reveal: bool,
    pub open_in_new_tab: bool,
    pub shift_bypass: bool,
    /// Provide file search entries to Spotlight (`true`).
    pub index_for_spotlight: bool,
    /// User-pinned custom sidebar bookmark paths (trimmed & deduplicated).
    pub custom_bookmarks: Vec<String>,
    /// Editable "New File" menu templates (sanitized, deduplicated by extension, capped at 24).
    #[serde(default = "default_new_file_templates")]
    pub new_file_templates: Vec<NanoFilesNewItemTemplate>,
}

impl Default for NanoFilesPreferences {
    fn default() -> Self {
        Self {
            enabled: true,
            startup_location: 0,
            show_cloud: true,
            default_view: 0,
            default_sort: 1,
            folders_first: true,
            show_hidden_files: false,
            show_extensions: true,
            item_checkboxes: false,
            show_quick_access: true,
            recent_directories: Vec::new(),
            show_drop_shelf: true,
            show_bookmarks_section: true,
            show_locations_section: true,
            confirm_eject_disk: true,
            sidebar_on_right: false,
            sidebar_collapsed: false,
            custom_sidebar_groups: Vec::new(),
            show_path_bar: true,
            double_click_open: true,
            compact_rows: false,
            quick_look_enabled: true,
            browse_archives_as_folders: true,
            calculate_folder_sizes: false,
            confirm_permanent_delete: true,
            show_thumbnails: true,
            default_terminal: 0,
            intercept_dock_finder: true,
            intercept_radial_explorer: true,
            intercept_win_e: true,
            default_file_manager: false,
            intercept_external_folders: false,
            intercept_reveal: false,
            open_in_new_tab: true,
            shift_bypass: true,
            index_for_spotlight: true,
            custom_bookmarks: Vec::new(),
            new_file_templates: default_new_file_templates(),
        }
    }
}

impl NanoFilesPreferences {
    /// Clamps enum indices to valid ranges and trims/deduplicates custom bookmarks and templates.
    pub fn normalize(&mut self) {
        if self.startup_location > 3 {
            self.startup_location = 0;
        }
        self.default_view = self.default_view.clamp(0, 2);
        self.default_sort = self.default_sort.clamp(0, 3);
        self.default_terminal = self.default_terminal.clamp(0, 2);
        let mut seen = HashSet::new();
        self.custom_bookmarks.retain_mut(|item| {
            *item = item.trim().to_owned();
            !item.is_empty() && seen.insert(item.to_lowercase())
        });
        normalize_new_file_templates(&mut self.new_file_templates);
        self.recent_directories.truncate(64);
        normalize_custom_sidebar_groups(&mut self.custom_sidebar_groups);
    }
}

fn normalize_new_file_templates(templates: &mut Vec<NanoFilesNewItemTemplate>) {
    let mut seen_ext = HashSet::new();
    templates.retain_mut(|item| {
        let ext: String = item
            .extension
            .trim()
            .trim_start_matches('.')
            .chars()
            .filter(|&c| {
                !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
                    && (c as u32) >= 32
            })
            .collect::<String>()
            .trim()
            .trim_matches('.')
            .to_ascii_lowercase();
        if ext.is_empty() || !seen_ext.insert(ext.clone()) {
            return false;
        }
        let trimmed_label = item.label.trim();
        item.label = if trimmed_label.is_empty() {
            ext.to_ascii_uppercase()
        } else {
            trimmed_label.to_owned()
        };
        item.extension = ext;
        true
    });
    templates.truncate(MAX_NEW_FILE_TEMPLATES);
}

fn normalize_custom_sidebar_groups(groups: &mut Vec<NanoFilesSidebarGroup>) {
    let mut seen_ids = HashSet::new();
    groups.retain_mut(|group| {
        group.id = group.id.trim().to_owned();
        group.title = group.title.trim().to_owned();
        if group.id.is_empty() || group.title.is_empty() {
            return false;
        }
        if !seen_ids.insert(group.id.to_lowercase()) {
            return false;
        }
        let mut seen_paths = HashSet::new();
        group.paths.retain_mut(|path| {
            *path = path.trim().to_owned();
            !path.is_empty() && seen_paths.insert(path.to_lowercase())
        });
        true
    });
    groups.truncate(MAX_CUSTOM_SIDEBAR_GROUPS);
}
