//! Persistent preferences for the built-in NanoArchive compression & archive manager.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

/// Default archive file extensions offered for per-user Windows file associations.
pub const DEFAULT_ARCHIVE_EXTENSIONS: &[&str] = &[
    ".zip", ".7z", ".rar", ".tar", ".tgz", ".gz", ".xz", ".txz", ".zst", ".tzst", ".bz2", ".tbz2",
];

/// Maximum number of associated archive extensions retained after normalization.
const MAX_ASSOCIATED_EXTENSIONS: usize = 64;

/// Default conflict policy index (`1` = AutoRename).
pub const DEFAULT_ARCHIVE_CONFLICT_POLICY: u32 = 1;
/// Default compression level index (`2` = Normal).
pub const DEFAULT_ARCHIVE_COMPRESS_LEVEL: u32 = 2;

/// Persistent NanoArchive preferences stored under `Preferences::archive`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NanoArchivePreferences {
    // General & extraction behavior
    /// Master switch enabling the built-in NanoArchive manager (`false` by default so existing
    /// system archivers such as 7-Zip are never silently preempted before user consent).
    pub enabled: bool,
    /// Set to `true` once the user has either accepted or dismissed the one-time NanoArchive
    /// recommendation prompt when opening NanoDock Settings.
    pub onboarding_prompt_dismissed: bool,
    /// Use Smart Extract by default to prevent loose-file spills and double-nested folders (`true`).
    pub smart_extract_default: bool,
    /// Open destination folder automatically after extraction completes (`true`).
    pub open_dest_after_extract: bool,
    /// Prefer opening destination folder in NanoFiles instead of File Explorer (`true`).
    pub open_dest_in_nanofiles: bool,
    /// Default file conflict policy: `0`=Ask, `1`=AutoRename, `2`=Overwrite, `3`=Skip, `4`=OverwriteOlder (`0..=4`, default `1`).
    pub default_conflict_policy: u32,
    /// Default filename codepage: `0`=Auto, `1`=UTF-8, `2`=GBK, `3`=Big5, `4`=Shift-JIS, `5`=EUC-KR, `6`=Windows-1252 (`0..=6`, default `0`).
    pub default_codepage: u32,
    /// Propagate Mark of the Web (`Zone.Identifier`) onto extracted executables/scripts (`true`).
    pub inherit_motw_zone: bool,
    /// Guard against zip bombs and extreme expansion ratios (`true`).
    pub zip_bomb_guard: bool,

    // Compression presets
    /// Default archive creation format: `0`=ZIP, `1`=7z, `2`=TAR.ZST, `3`=TAR.GZ, `4`=TAR.XZ (`0..=4`, default `0`).
    pub default_create_format: u32,
    /// Default compression level: `0`=Store, `1`=Fast, `2`=Normal, `3`=High, `4`=Ultra (`0..=4`, default `2`).
    pub default_compress_level: u32,
    /// Prefer AES-256 encryption when creating encrypted ZIP archives (`true`).
    pub zip_use_aes256: bool,
    /// Encrypt archive headers / filenames when creating encrypted 7z archives (`true`).
    pub sevenz_encrypt_headers: bool,
    /// Automatically exclude OS junk files (`.DS_Store`, `Thumbs.db`, `desktop.ini`, `__MACOSX`) (`true`).
    pub exclude_os_junk_files: bool,
    /// Automatically exclude common dev build directories (`target/`, `node_modules/`, `.git/`) (`false`).
    pub exclude_dev_build_dirs: bool,

    // Password vault, UI & NanoFiles integration
    /// Silently try saved DPAPI vault passwords when opening/extracting encrypted archives (`true`).
    pub auto_try_saved_passwords: bool,
    /// Show the collapsible internal folder tree sidebar in the standalone window (`true`).
    pub show_tree_sidebar: bool,
    /// Double-click archive behavior in NanoFiles: `0`=virtual browse, `1`=NanoArchive window (`0..=1`, default `0`).
    pub nanofiles_double_click_mode: u32,
    /// Bounded parallel batch task count (`1..=3`, default `1`).
    pub max_parallel_tasks: u32,

    // System file associations & optional external decoder
    /// Register per-user archive file associations (`HKCU\Software\Classes` + `RegisteredApplications`) (`false`).
    pub register_file_associations: bool,
    /// Register Windows File Explorer cascading context menu (`false`).
    pub register_explorer_menu: bool,
    /// Normalized lowercase dot-prefixed extensions enabled for per-user file associations.
    pub associated_extensions: Vec<String>,
    /// Optional external `7z.exe` path for fallback decoding of exotic formats (`None`).
    pub external_7z_path: Option<String>,
}

impl Default for NanoArchivePreferences {
    fn default() -> Self {
        Self {
            enabled: false,
            onboarding_prompt_dismissed: false,
            smart_extract_default: true,
            open_dest_after_extract: true,
            open_dest_in_nanofiles: true,
            default_conflict_policy: DEFAULT_ARCHIVE_CONFLICT_POLICY,
            default_codepage: 0,
            inherit_motw_zone: true,
            zip_bomb_guard: true,
            default_create_format: 0,
            default_compress_level: DEFAULT_ARCHIVE_COMPRESS_LEVEL,
            zip_use_aes256: true,
            sevenz_encrypt_headers: true,
            exclude_os_junk_files: true,
            exclude_dev_build_dirs: false,
            auto_try_saved_passwords: true,
            show_tree_sidebar: true,
            nanofiles_double_click_mode: 0,
            max_parallel_tasks: 1,
            register_file_associations: false,
            register_explorer_menu: false,
            associated_extensions: DEFAULT_ARCHIVE_EXTENSIONS
                .iter()
                .map(|ext| (*ext).to_owned())
                .collect(),
            external_7z_path: None,
        }
    }
}

fn sanitize_archive_extension(raw: &str) -> Option<String> {
    let body: String = raw
        .trim()
        .trim_start_matches('.')
        .chars()
        .filter(|&c| {
            !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
                && (c as u32) >= 32
                && !c.is_whitespace()
        })
        .collect::<String>()
        .trim_matches('.')
        .to_ascii_lowercase();
    if body.is_empty() {
        None
    } else {
        Some(format!(".{body}"))
    }
}

impl NanoArchivePreferences {
    /// Clamps numeric/enum preferences into valid ranges, deduplicates lowercase extensions,
    /// and sanitizes the optional external `7z.exe` path.
    pub fn normalize(&mut self) {
        self.default_conflict_policy = self.default_conflict_policy.min(4);
        self.default_codepage = self.default_codepage.min(6);
        self.default_create_format = self.default_create_format.min(4);
        self.default_compress_level = self.default_compress_level.min(4);
        self.nanofiles_double_click_mode = self.nanofiles_double_click_mode.min(1);
        self.max_parallel_tasks = self.max_parallel_tasks.clamp(1, 3);

        let mut seen = HashSet::new();
        self.associated_extensions.retain_mut(|ext| {
            let Some(clean) = sanitize_archive_extension(ext) else {
                return false;
            };
            if !seen.insert(clean.clone()) {
                return false;
            }
            *ext = clean;
            true
        });
        self.associated_extensions.truncate(MAX_ASSOCIATED_EXTENSIONS);

        self.external_7z_path = self
            .external_7z_path
            .take()
            .map(|p| p.trim().to_owned())
            .filter(|p| !p.is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_legacy_empty_json_match_spec() {
        let def = NanoArchivePreferences::default();
        assert!(!def.enabled);
        assert!(!def.onboarding_prompt_dismissed);
        assert!(def.smart_extract_default);
        assert!(def.open_dest_after_extract);
        assert!(def.open_dest_in_nanofiles);
        assert_eq!(def.default_conflict_policy, 1);
        assert_eq!(def.default_codepage, 0);
        assert!(def.inherit_motw_zone);
        assert!(def.zip_bomb_guard);
        assert_eq!(def.default_create_format, 0);
        assert_eq!(def.default_compress_level, 2);
        assert!(def.zip_use_aes256);
        assert!(def.sevenz_encrypt_headers);
        assert!(def.exclude_os_junk_files);
        assert!(!def.exclude_dev_build_dirs);
        assert!(def.auto_try_saved_passwords);
        assert!(def.show_tree_sidebar);
        assert_eq!(def.nanofiles_double_click_mode, 0);
        assert_eq!(def.max_parallel_tasks, 1);
        assert!(!def.register_file_associations);
        assert!(!def.register_explorer_menu);
        assert_eq!(def.associated_extensions.len(), 12);
        assert_eq!(def.associated_extensions[0], ".zip");
        assert_eq!(def.associated_extensions[11], ".tbz2");
        assert_eq!(def.external_7z_path, None);

        let legacy: NanoArchivePreferences =
            serde_json::from_str("{}").expect("empty legacy json must deserialize");
        assert_eq!(legacy, def);
    }

    #[test]
    fn normalize_clamps_ranges_dedupes_extensions_and_trims_external_path() {
        let mut prefs = NanoArchivePreferences {
            default_conflict_policy: 99,
            default_codepage: 42,
            default_create_format: 10,
            default_compress_level: 7,
            nanofiles_double_click_mode: 3,
            max_parallel_tasks: 0,
            associated_extensions: vec![
                "  ZIP ".into(),
                ".zip".into(),
                "7Z".into(),
                "..rar".into(),
                "   ".into(),
                "bad/ext".into(),
                ".TAR.GZ".into(),
            ],
            external_7z_path: Some("   ".into()),
            ..NanoArchivePreferences::default()
        };
        prefs.normalize();

        assert_eq!(prefs.default_conflict_policy, 4);
        assert_eq!(prefs.default_codepage, 6);
        assert_eq!(prefs.default_create_format, 4);
        assert_eq!(prefs.default_compress_level, 4);
        assert_eq!(prefs.nanofiles_double_click_mode, 1);
        assert_eq!(prefs.max_parallel_tasks, 1);
        assert_eq!(
            prefs.associated_extensions,
            vec![".zip", ".7z", ".rar", ".badext", ".tar.gz"]
        );
        assert_eq!(prefs.external_7z_path, None);

        prefs.max_parallel_tasks = 99;
        prefs.external_7z_path = Some(r"  C:\Program Files\7-Zip\7z.exe  ".into());
        prefs.normalize();
        assert_eq!(prefs.max_parallel_tasks, 3);
        assert_eq!(
            prefs.external_7z_path.as_deref(),
            Some(r"C:\Program Files\7-Zip\7z.exe")
        );
    }
}
