//! Pure UI data models, sizing constants, and action enums for NanoArchive.

use std::sync::Arc;

use nano_i18n::UiLocale;
use shell_ui::i18n::archive::ArchiveStrings;

/// Default NanoArchive standalone window dimensions in DIPs (balanced 1.41:1 ratio).
pub const NANOARCHIVE_DEFAULT_SIZE: (f32, f32) = (820.0, 580.0);
/// Minimum NanoArchive standalone window dimensions in DIPs.
pub const NANOARCHIVE_MIN_SIZE: (f32, f32) = (680.0, 480.0);
/// Standalone New Archive Wizard default dimensions in DIPs (simple beginner view).
pub const NANOARCHIVE_WIZARD_SIZE: (f32, f32) = (560.0, 460.0);
/// Standalone New Archive Wizard dimensions when the right-side Advanced drawer is expanded.
pub const NANOARCHIVE_WIZARD_EXPANDED_SIZE: (f32, f32) = (840.0, 500.0);
/// Minimum standalone New Archive Wizard dimensions in DIPs.
pub const NANOARCHIVE_WIZARD_MIN_SIZE: (f32, f32) = (480.0, 400.0);
/// Visible card width of the top-right Liquid Glass Silent Operation HUD in DIPs
/// (aligned with the system notification lane).
pub const NANOARCHIVE_HUD_CARD_WIDTH_DIP: f32 = 356.0;
/// Visible card height while an archive operation is running or paused (header + progress + speed).
pub const NANOARCHIVE_HUD_RUNNING_HEIGHT_DIP: f32 = 132.0;
/// Visible card height once an archive operation completes or fails (header + summary/action footer).
pub const NANOARCHIVE_HUD_COMPACT_HEIGHT_DIP: f32 = 110.0;
/// Continuous squircle corner radius of the Liquid Glass HUD card (matching system notifications).
pub const NANOARCHIVE_HUD_RADIUS_DIP: f32 = 20.0;
/// Outer transparent shadow breathing margin around the HUD card (matches `POPOVER_SHADOW_MARGIN_DIP`
/// so `FloatingElevation::Panel` shadows never clip on any edge).
pub const NANOARCHIVE_HUD_SHADOW_MARGIN_DIP: f32 = 36.0;
/// Transparent host window dimensions in DIPs (`356×132` max card + `36pt` shadow margin per side).
pub const NANOARCHIVE_HUD_SIZE: (f32, f32) = (
    NANOARCHIVE_HUD_CARD_WIDTH_DIP + NANOARCHIVE_HUD_SHADOW_MARGIN_DIP * 2.0,
    NANOARCHIVE_HUD_RUNNING_HEIGHT_DIP + NANOARCHIVE_HUD_SHADOW_MARGIN_DIP * 2.0,
);

/// Returns the visible Liquid Glass card height in DIPs for a given HUD lifecycle status.
#[inline]
#[must_use]
pub const fn hud_card_height_dip(status: ProgressHudStatus) -> f32 {
    match status {
        ProgressHudStatus::Running | ProgressHudStatus::Paused => NANOARCHIVE_HUD_RUNNING_HEIGHT_DIP,
        ProgressHudStatus::Completed | ProgressHudStatus::Failed => NANOARCHIVE_HUD_COMPACT_HEIGHT_DIP,
    }
}

pub const ARCHIVE_TITLEBAR_HEIGHT_DIP: f32 = 36.0;
pub const ARCHIVE_TOOLBAR_HEIGHT_DIP: f32 = 46.0;
pub const ARCHIVE_LIST_HEADER_HEIGHT_DIP: f32 = 28.0;
pub const ARCHIVE_BOTTOM_BAR_HEIGHT_DIP: f32 = 28.0;
pub const ARCHIVE_SIDEBAR_WIDTH_DIP: f32 = 196.0;
pub const ARCHIVE_TREE_INDENT_DIP: f32 = 15.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ArchiveWindowMode { #[default] Hub, Explorer, CompressWizard }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ArchiveHubTab { #[default] Workspace, Recents, Queue, Convert, Vault, Associations }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ArchiveQuickFilter { #[default] All, Documents, Images, Encrypted }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ArchiveSortField { #[default] Name, Size, Packed, Ratio, Modified }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ArchiveSortDir { #[default] Asc, Desc }

impl ArchiveSortDir {
    #[inline]
    pub const fn toggled(self) -> Self {
        match self { Self::Asc => Self::Desc, Self::Desc => Self::Asc }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ArchiveCodepageOption { #[default] Auto, Utf8, Gbk, Big5, ShiftJis, EucKr, Windows1252 }

impl ArchiveCodepageOption {
    pub const ALL: [Self; 7] = [
        Self::Auto, Self::Utf8, Self::Gbk, Self::Big5, Self::ShiftJis, Self::EucKr, Self::Windows1252,
    ];

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Utf8 => "UTF-8",
            Self::Gbk => "GBK",
            Self::Big5 => "Big5",
            Self::ShiftJis => "Shift-JIS",
            Self::EucKr => "EUC-KR",
            Self::Windows1252 => "Win-1252",
        }
    }

    pub fn display_label(self, auto_word: &str, detected: &str) -> String {
        match self {
            Self::Auto if !detected.is_empty() => format!("{auto_word} ({detected})"),
            Self::Auto => auto_word.to_owned(),
            Self::Utf8 => "UTF-8".to_owned(),
            Self::Gbk => "GBK (简体中文)".to_owned(),
            Self::Big5 => "Big5 (繁體中文)".to_owned(),
            Self::ShiftJis => "Shift-JIS (日本語)".to_owned(),
            Self::EucKr => "EUC-KR (한국어)".to_owned(),
            Self::Windows1252 => "Windows-1252".to_owned(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ArchiveFormatPreset { #[default] Zip, SevenZ, TarXz, TarGz }

impl ArchiveFormatPreset {
    pub const ALL: [Self; 4] = [Self::Zip, Self::SevenZ, Self::TarXz, Self::TarGz];

    pub const fn badge(self) -> &'static str {
        match self { Self::Zip => "ZIP", Self::SevenZ => "7Z", Self::TarXz => "TAR.XZ", Self::TarGz => "TAR.GZ" }
    }

    pub const fn ext(self) -> &'static str {
        match self { Self::Zip => ".zip", Self::SevenZ => ".7z", Self::TarXz => ".tar.xz", Self::TarGz => ".tar.gz" }
    }

    pub const fn subtitle(self, locale: UiLocale) -> &'static str {
        match (locale, self) {
            (UiLocale::EnUs, Self::Zip) => "Universal · Fast AES-256",
            (UiLocale::EnUs, Self::SevenZ) => "Highest Ratio · Hide Names",
            (UiLocale::EnUs, Self::TarXz) => "LZMA2 · Compact Release",
            (UiLocale::EnUs, Self::TarGz) => "POSIX · Server Standard",
            (_, Self::Zip) => "通用兼容 · 极速 AES-256",
            (_, Self::SevenZ) => "最高压缩率 · 支持隐藏文件名",
            (_, Self::TarXz) => "LZMA2 高压缩 · 源码发行",
            (_, Self::TarGz) => "跨平台 · 服务器标准格式",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ArchiveSplitPreset { #[default] None, Mb10, Mb100, Mb700, Gb4 }

impl ArchiveSplitPreset {
    pub const ALL: [Self; 5] = [Self::None, Self::Mb10, Self::Mb100, Self::Mb700, Self::Gb4];

    pub fn label(self, s: &ArchiveStrings) -> &'static str {
        match self {
            Self::None => s.split_none,
            Self::Mb10 => "10 MB",
            Self::Mb100 => "100 MB",
            Self::Mb700 => "700 MB",
            Self::Gb4 => "4 GB",
        }
    }

    pub const fn bytes(self) -> Option<u64> {
        match self {
            Self::None => None,
            Self::Mb10 => Some(10 * 1024 * 1024),
            Self::Mb100 => Some(100 * 1024 * 1024),
            Self::Mb700 => Some(700 * 1024 * 1024),
            Self::Gb4 => Some(4 * 1024 * 1024 * 1024),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ArchiveEntryKind { Folder, #[default] Document, Image, Code, Audio, Video, Archive, Executable, Other }

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveEntryRow {
    pub id: String,
    pub name: String,
    pub full_path: String,
    pub parent_dir: String,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub packed_bytes: u64,
    pub modified_epoch: i64,
    pub modified_label: String,
    pub encrypted: bool,
    pub kind: ArchiveEntryKind,
    pub crc32: Option<u32>,
}

impl ArchiveEntryRow {
    pub fn compression_ratio_pct(&self) -> f32 {
        if self.is_dir || self.size_bytes == 0 { return 0.0; }
        let saved = self.size_bytes.saturating_sub(self.packed_bytes) as f64;
        ((saved / self.size_bytes as f64) * 100.0).clamp(0.0, 100.0) as f32
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveTreeNode {
    pub path: String,
    pub name: String,
    pub depth: u16,
    pub expanded: bool,
    pub has_children: bool,
    pub item_count: usize,
}

#[derive(Clone, Debug, Default)]
pub struct ArchiveTabState {
    pub id: u64,
    pub title: String,
    pub archive_path: String,
    pub format_badge: String,
    pub encryption_badge: Option<String>,
    pub current_dir: String,
    pub codepage: ArchiveCodepageOption,
    pub detected_codepage_label: String,
    pub entries: Vec<ArchiveEntryRow>,
    pub tree_nodes: Vec<ArchiveTreeNode>,
    pub selected_ids: Vec<String>,
    pub focused_index: Option<usize>,
    pub quick_filter: ArchiveQuickFilter,
    pub sort_field: ArchiveSortField,
    pub sort_dir: ArchiveSortDir,
    pub scroll_offset: f32,
    pub total_uncompressed: u64,
    pub total_packed: u64,
    pub is_readonly: bool,
    pub missing_volume: Option<String>,
}

impl ArchiveTabState {
    pub fn total_savings_pct(&self) -> f32 {
        if self.total_uncompressed == 0 { return 0.0; }
        let saved = self.total_uncompressed.saturating_sub(self.total_packed) as f64;
        ((saved / self.total_uncompressed as f64) * 100.0).clamp(0.0, 100.0) as f32
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentArchiveCard {
    pub path: String,
    pub name: String,
    pub format_badge: String,
    pub size_label: String,
    pub ratio_label: String,
    pub meta_label: String,
    pub encrypted: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ArchiveTaskStatus { Queued, #[default] Running, Paused, Completed, Failed }

#[derive(Clone, Debug, PartialEq)]
pub struct ArchiveQueueCard {
    pub task_id: u64,
    pub title: String,
    pub detail: String,
    pub progress: f32,
    pub speed_label: String,
    pub eta_label: String,
    pub status: ArchiveTaskStatus,
    pub output_dir: String,
    pub error_message: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultPasswordItem {
    pub id: String,
    pub label: String,
    pub masked_preview: String,
    pub secret_preview: String,
    pub revealed: bool,
    pub use_count: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssocExtChip {
    pub ext: String,
    pub label: String,
    pub registered: bool,
    pub is_default: bool,
}

/// Single staged file or folder previewed inside the standalone New Archive Wizard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WizardSourceItem {
    pub path: String,
    pub name: String,
    pub is_dir: bool,
    pub size_bytes: u64,
}

#[derive(Clone, Debug, Default)]
pub struct CompressWizardState {
    pub source_paths: Vec<String>,
    pub preview_items: Vec<WizardSourceItem>,
    pub source_total_bytes: u64,
    pub output_name: rune::TextEdit,
    pub output_dir: String,
    pub format: ArchiveFormatPreset,
    pub level: u8,
    pub password: rune::TextEdit,
    pub show_password: bool,
    pub encrypt_names: bool,
    pub split_preset: ArchiveSplitPreset,
    pub exclude_junk: bool,
    pub exclude_dev: bool,
    pub delete_sources: bool,
    pub advanced_open: bool,
}

impl CompressWizardState {
    pub fn estimated_size_bytes(&self) -> u64 {
        let ratio = match (self.format, self.level) {
            (_, 0) => 1.00,
            (ArchiveFormatPreset::Zip, 1) => 0.62,
            (ArchiveFormatPreset::Zip, 2) => 0.48,
            (ArchiveFormatPreset::Zip, 3) => 0.42,
            (ArchiveFormatPreset::Zip, _) => 0.39,
            (ArchiveFormatPreset::SevenZ, 1) => 0.45,
            (ArchiveFormatPreset::SevenZ, 2) => 0.31,
            (ArchiveFormatPreset::SevenZ, 3) => 0.25,
            (ArchiveFormatPreset::SevenZ, _) => 0.21,
            (ArchiveFormatPreset::TarXz, 1) => 0.48,
            (ArchiveFormatPreset::TarXz, 2) => 0.34,
            (ArchiveFormatPreset::TarXz, 3) => 0.27,
            (ArchiveFormatPreset::TarXz, _) => 0.23,
            (ArchiveFormatPreset::TarGz, 1) => 0.60,
            (ArchiveFormatPreset::TarGz, 2) => 0.47,
            (ArchiveFormatPreset::TarGz, 3) => 0.41,
            (ArchiveFormatPreset::TarGz, _) => 0.38,
        };
        (self.source_total_bytes as f64 * ratio).round() as u64
    }

    pub const fn estimated_ram_label(&self) -> &'static str {
        match (self.format, self.level) {
            (_, 0) => "~8 MB",
            (ArchiveFormatPreset::SevenZ | ArchiveFormatPreset::TarXz, 1) => "~48 MB",
            (ArchiveFormatPreset::SevenZ | ArchiveFormatPreset::TarXz, 2) => "~96 MB",
            (ArchiveFormatPreset::SevenZ | ArchiveFormatPreset::TarXz, 3) => "~256 MB",
            (ArchiveFormatPreset::SevenZ | ArchiveFormatPreset::TarXz, _) => "~680 MB",
            (_, 4..) => "~64 MB",
            _ => "~24 MB",
        }
    }

    pub const fn estimated_threads_label(&self) -> &'static str {
        match self.level {
            0 => "1T I/O",
            1 => "4T Fast",
            2 => "Auto MT",
            3 => "Max MT",
            _ => "Max MT (Solid)",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TempEditBannerState {
    pub archive_path: String,
    pub archive_name: String,
    pub file_name: String,
    pub entry_path: String,
    pub temp_path: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArchiveToolbarMenu { Extract, Codepage }

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ArchiveDialogState {
    #[default]
    None,
    PasswordPrompt { archive_name: String, error: Option<String> },
    TestReport {
        archive_name: String, passed: bool, checked_entries: usize,
        total_bytes_label: String, corrupted_items: Vec<String>, elapsed_ms: u64,
    },
    ZipBombAlert {
        archive_name: String, uncompressed_label: String, packed_label: String,
        ratio_label: String, reason: String,
    },
    QuickLook {
        entry_name: String, entry_path: String, size_label: String, mime_label: String,
        text_preview: String, is_image: bool, truncated: bool,
    },
    RenameEntry { entry_path: String },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ProgressHudKind { #[default] Extract, Compress, Convert, Test }

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ProgressHudStatus { #[default] Running, Paused, Completed, Failed }

#[derive(Clone)]
pub struct ProgressHudState {
    pub locale: UiLocale,
    pub dark: bool,
    pub reduce_transparency: bool,
    pub window_active: bool,
    pub task_id: u64,
    pub kind: ProgressHudKind,
    pub operation_title: String,
    pub archive_name: String,
    pub current_file: String,
    pub progress: f32,
    pub speed_label: String,
    pub eta_label: String,
    pub processed_items: usize,
    pub total_items: usize,
    pub processed_bytes_label: String,
    pub status: ProgressHudStatus,
    pub output_dir: String,
    pub error_message: Option<String>,
    pub on_action: Option<Arc<dyn Fn(ArchiveAction) + Send + Sync>>,
}

impl Default for ProgressHudState {
    fn default() -> Self {
        Self {
            locale: UiLocale::ZhCn, dark: false, reduce_transparency: false, window_active: true,
            task_id: 1, kind: ProgressHudKind::Extract, operation_title: String::new(),
            archive_name: String::new(), current_file: String::new(), progress: 0.0,
            speed_label: String::new(), eta_label: String::new(),
            processed_items: 0, total_items: 0, processed_bytes_label: String::new(),
            status: ProgressHudStatus::Running, output_dir: String::new(),
            error_message: None, on_action: None,
        }
    }
}

impl ProgressHudState {
    pub fn emit(&self, action: ArchiveAction) {
        if let Some(cb) = &self.on_action { cb(action); }
    }

    /// Resolves the state-aware primary card headline so completed/paused/failed operations never
    /// stay stuck displaying an in-progress title like `"智能解压中…"`.
    #[must_use]
    pub fn resolved_title(&self, s: &ArchiveStrings) -> String {
        match (self.kind, self.status) {
            (ProgressHudKind::Extract, ProgressHudStatus::Running) => {
                if self.operation_title.trim().is_empty() {
                    s.hud_extracting.to_owned()
                } else {
                    self.operation_title.clone()
                }
            }
            (ProgressHudKind::Extract, ProgressHudStatus::Paused) => s.hud_extract_paused.to_owned(),
            (ProgressHudKind::Extract, ProgressHudStatus::Completed) => s.hud_extract_done.to_owned(),
            (ProgressHudKind::Extract, ProgressHudStatus::Failed) => s.hud_extract_failed.to_owned(),
            (ProgressHudKind::Compress, ProgressHudStatus::Running) => {
                if self.operation_title.trim().is_empty() {
                    s.hud_compressing.to_owned()
                } else {
                    self.operation_title.clone()
                }
            }
            (ProgressHudKind::Compress, ProgressHudStatus::Paused) => s.hud_compress_paused.to_owned(),
            (ProgressHudKind::Compress, ProgressHudStatus::Completed) => s.hud_compress_done.to_owned(),
            (ProgressHudKind::Compress, ProgressHudStatus::Failed) => s.hud_compress_failed.to_owned(),
            (ProgressHudKind::Convert, ProgressHudStatus::Running) => {
                if self.operation_title.trim().is_empty() {
                    s.hud_converting.to_owned()
                } else {
                    self.operation_title.clone()
                }
            }
            (ProgressHudKind::Convert, ProgressHudStatus::Paused) => s.hud_convert_paused.to_owned(),
            (ProgressHudKind::Convert, ProgressHudStatus::Completed) => s.hud_convert_done.to_owned(),
            (ProgressHudKind::Convert, ProgressHudStatus::Failed) => s.hud_convert_failed.to_owned(),
            (ProgressHudKind::Test, ProgressHudStatus::Running) => {
                if self.operation_title.trim().is_empty() {
                    s.hud_testing.to_owned()
                } else {
                    self.operation_title.clone()
                }
            }
            (ProgressHudKind::Test, ProgressHudStatus::Paused) => s.hud_test_paused.to_owned(),
            (ProgressHudKind::Test, ProgressHudStatus::Completed) => s.hud_test_done.to_owned(),
            (ProgressHudKind::Test, ProgressHudStatus::Failed) => s.hud_test_failed.to_owned(),
        }
    }

    /// Formats a concise completion summary line (e.g. `"已解压 18 项 · 42.6 MB"` or destination
    /// folder leaf name) for the compact completed footer.
    #[must_use]
    pub fn completed_summary(&self, s: &ArchiveStrings) -> String {
        let count = self.processed_items.max(self.total_items);
        let bytes = self.processed_bytes_label.trim();
        let prefix = match self.kind {
            ProgressHudKind::Compress => s.hud_compressed_prefix,
            _ => s.hud_extracted_prefix,
        };
        if count > 0 && !bytes.is_empty() {
            return format!("{prefix} {count} {} · {bytes}", s.items_unit);
        }
        if count > 0 {
            return format!("{prefix} {count} {}", s.items_unit);
        }
        if !bytes.is_empty() {
            return format!("{prefix} {bytes}");
        }
        let leaf = std::path::Path::new(&self.output_dir)
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.trim().is_empty());
        if let Some(folder) = leaf {
            return folder.to_owned();
        }
        self.archive_name.clone()
    }
}

/// Pure-UI state for the standalone New Archive Wizard window (`"archive_wizard"`).
#[derive(Clone)]
pub struct CompressWizardWindowState {
    pub locale: UiLocale,
    pub dark: bool,
    pub reduce_transparency: bool,
    pub window_active: bool,
    pub drag_over_active: bool,
    pub wizard: CompressWizardState,
    pub on_action: Option<Arc<dyn Fn(ArchiveAction) + Send + Sync>>,
    pub on_window_control: Option<Arc<dyn Fn(ArchiveWindowControl) + Send + Sync>>,
}

impl Default for CompressWizardWindowState {
    fn default() -> Self {
        Self {
            locale: UiLocale::ZhCn,
            dark: false,
            reduce_transparency: false,
            window_active: true,
            drag_over_active: false,
            wizard: CompressWizardState {
                format: ArchiveFormatPreset::Zip,
                level: 2,
                encrypt_names: true,
                exclude_junk: true,
                ..Default::default()
            },
            on_action: None,
            on_window_control: None,
        }
    }
}

impl CompressWizardWindowState {
    pub fn emit(&self, action: ArchiveAction) {
        if let Some(cb) = &self.on_action {
            cb(action);
        }
    }

    pub fn emit_window_control(&self, control: ArchiveWindowControl) {
        if let Some(cb) = &self.on_window_control {
            cb(control);
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ExtractModeOption { #[default] Smart, Subfolder, Here }

impl ExtractModeOption {
    pub const ALL: [Self; 3] = [Self::Smart, Self::Subfolder, Self::Here];

    pub const fn label(self, s: &ArchiveStrings) -> &'static str {
        match self {
            Self::Smart => s.extract_mode_smart,
            Self::Subfolder => s.extract_mode_subfolder,
            Self::Here => s.extract_mode_here,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ExtractConflictOption { #[default] AutoRename, Overwrite, Skip, OverwriteOlder }

impl ExtractConflictOption {
    pub const ALL: [Self; 4] = [Self::AutoRename, Self::Overwrite, Self::Skip, Self::OverwriteOlder];

    pub const fn label(self, s: &ArchiveStrings) -> &'static str {
        match self {
            Self::AutoRename => s.extract_conflict_rename,
            Self::Overwrite => s.extract_conflict_overwrite,
            Self::Skip => s.extract_conflict_skip,
            Self::OverwriteOlder => s.extract_conflict_older,
        }
    }

    pub const fn from_pref(pref: u32) -> Self {
        match pref {
            2 => Self::Overwrite,
            3 => Self::Skip,
            4 => Self::OverwriteOlder,
            _ => Self::AutoRename,
        }
    }

    pub const fn to_pref(self) -> u32 {
        match self {
            Self::AutoRename => 1,
            Self::Overwrite => 2,
            Self::Skip => 3,
            Self::OverwriteOlder => 4,
        }
    }
}

/// Interactive right-side Smart Extract drawer embedded inside the NanoArchive Explorer view.
#[derive(Clone, Debug, PartialEq)]
pub struct ExtractPanelState {
    pub open: bool,
    pub dest_dir: String,
    pub mode: ExtractModeOption,
    pub conflict: ExtractConflictOption,
    pub only_selected: bool,
    pub open_after: bool,
    pub active_task_id: Option<u64>,
    pub progress: f32,
    pub current_file: String,
    pub speed_label: String,
    pub eta_label: String,
    pub status: Option<ProgressHudStatus>,
    pub output_dir: String,
    pub error_message: Option<String>,
}

impl Default for ExtractPanelState {
    fn default() -> Self {
        Self {
            open: false,
            dest_dir: String::new(),
            mode: ExtractModeOption::Smart,
            conflict: ExtractConflictOption::AutoRename,
            only_selected: false,
            open_after: true,
            active_task_id: None,
            progress: 0.0,
            current_file: String::new(),
            speed_label: String::new(),
            eta_label: String::new(),
            status: None,
            output_dir: String::new(),
            error_message: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArchiveWindowControl { Minimize, ToggleMaximize, Close }

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArchiveAction {
    SwitchTab(usize), CloseTab(usize), OpenArchiveDialog, OpenArchivePath(String),
    BatchSmartExtract, OpenCompressWizard, SmartExtract, ExtractHere, ExtractToDir,
    ExtractSelected, ExtractDrawerToggle(bool), ExtractDrawerBrowseDest, ExtractDrawerStart,
    AddFilesDialog, DropPaths(Vec<String>), DeleteSelected,
    BeginRename(String), CommitRename { entry_path: String, new_name: String },
    OpenEntry(String), TestArchive, QuickLook(String), SwitchCodepage(ArchiveCodepageOption),
    SetQuickFilter(ArchiveQuickFilter), SetSearchQuery(String), FocusSearch,
    SetSort(ArchiveSortField, ArchiveSortDir), SelectTreeDir(String), SelectHubTab(ArchiveHubTab),
    ClearRecents, QueuePause(u64), QueueResume(u64), QueueCancel(u64),
    QueueRevealFolder(String), SetQueueParallel(bool),
    StartConvert { sources: Vec<String>, target: ArchiveFormatPreset },
    VaultAdd { label: String, secret: String }, VaultRemove(String),
    VaultToggleReveal(String), VaultClearAll, ToggleAssocExt(String),
    OpenWindowsDefaultApps, RestoreAssociations, WizardFormatChanged(ArchiveFormatPreset),
    WizardLevelChanged(u8), WizardDropPaths(Vec<String>), WizardAddFilesDialog,
    WizardAddFolderDialog, WizardRemoveSource(String), WizardToggleAdvanced(bool),
    WizardStartCompress,
    TempEditUpdate { archive_path: String, entry_path: String, temp_path: String }, TempEditIgnore(String),
    DialogConfirmPassword { password: String, remember: bool },
    DialogBombAbort, DialogBombBrowseOnly, DialogDismiss, OpenSettings, HudClose(u64),
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB { format!("{:.2} GB", b / GB) }
    else if b >= MB { format!("{:.1} MB", b / MB) }
    else if b >= KB { format!("{:.1} KB", b / KB) }
    else { format!("{bytes} B") }
}

pub fn password_strength_score(pw: &str) -> u8 {
    if pw.is_empty() { return 0; }
    let mut score = 1u8 + u8::from(pw.len() >= 8);
    let upper = pw.chars().any(|c| c.is_ascii_uppercase());
    let lower = pw.chars().any(|c| c.is_ascii_lowercase());
    let digit = pw.chars().any(|c| c.is_ascii_digit());
    let sym = pw.chars().any(|c| !c.is_ascii_alphanumeric());
    if (upper && lower) || (digit && (upper || lower)) { score += 1; }
    if pw.len() >= 12 && sym && digit { score += 1; }
    score.min(4)
}
