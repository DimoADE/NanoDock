//! Frozen domain models, errors, options, and snapshots for `shell-archive`.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Supported archive and single-stream compression formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ArchiveFormat {
    Zip,
    SevenZ,
    Tar,
    TarGz,
    TarXz,
    TarZst,
    TarBz2,
    Gzip,
    Xz,
    Zstd,
    Bzip2,
    Rar,
}

impl ArchiveFormat {
    /// Short uppercase badge label (e.g. `"ZIP"`, `"7Z"`, `"TAR.ZST"`).
    #[must_use]
    pub const fn badge(self) -> &'static str {
        match self {
            Self::Zip => "ZIP",
            Self::SevenZ => "7Z",
            Self::Tar => "TAR",
            Self::TarGz => "TAR.GZ",
            Self::TarXz => "TAR.XZ",
            Self::TarZst => "TAR.ZST",
            Self::TarBz2 => "TAR.BZ2",
            Self::Gzip => "GZ",
            Self::Xz => "XZ",
            Self::Zstd => "ZST",
            Self::Bzip2 => "BZ2",
            Self::Rar => "RAR",
        }
    }

    /// Canonical lowercase extension without leading dot.
    #[must_use]
    pub const fn canonical_ext(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::SevenZ => "7z",
            Self::Tar => "tar",
            Self::TarGz => "tar.gz",
            Self::TarXz => "tar.xz",
            Self::TarZst => "tar.zst",
            Self::TarBz2 => "tar.bz2",
            Self::Gzip => "gz",
            Self::Xz => "xz",
            Self::Zstd => "zst",
            Self::Bzip2 => "bz2",
            Self::Rar => "rar",
        }
    }

    /// Whether in-place add/delete/rename editing is supported in pure Rust.
    #[must_use]
    pub const fn supports_in_place_edit(self) -> bool {
        matches!(
            self,
            Self::Zip | Self::SevenZ | Self::Tar | Self::TarGz | Self::TarXz
        )
    }

    /// Whether creating new archives in this format is supported in pure Rust.
    #[must_use]
    pub const fn supports_create(self) -> bool {
        matches!(
            self,
            Self::Zip
                | Self::SevenZ
                | Self::Tar
                | Self::TarGz
                | Self::TarXz
                | Self::Gzip
                | Self::Xz
        )
    }

    /// Whether this format is a multi-entry container (vs a single-file stream).
    #[must_use]
    pub const fn is_container(self) -> bool {
        !matches!(self, Self::Gzip | Self::Xz | Self::Zstd | Self::Bzip2)
    }
}

/// Filename character encoding / codepage for legacy non-UTF-8 archives.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Codepage {
    #[default]
    Auto,
    Utf8,
    Gbk,
    Big5,
    ShiftJis,
    EucKr,
    Windows1252,
}

impl Codepage {
    /// All selectable codepage presets in UI display order.
    pub const ALL: [Self; 7] = [
        Self::Auto,
        Self::Utf8,
        Self::Gbk,
        Self::Big5,
        Self::ShiftJis,
        Self::EucKr,
        Self::Windows1252,
    ];

    /// Short display token for toolbar capsules and JSON output.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "AUTO",
            Self::Utf8 => "UTF-8",
            Self::Gbk => "GBK",
            Self::Big5 => "Big5",
            Self::ShiftJis => "Shift-JIS",
            Self::EucKr => "EUC-KR",
            Self::Windows1252 => "Windows-1252",
        }
    }

    /// Maps a persisted numeric preference index (`0..=6`) into a [`Codepage`].
    #[must_use]
    pub const fn from_pref_index(idx: u32) -> Self {
        match idx {
            1 => Self::Utf8,
            2 => Self::Gbk,
            3 => Self::Big5,
            4 => Self::ShiftJis,
            5 => Self::EucKr,
            6 => Self::Windows1252,
            _ => Self::Auto,
        }
    }

    /// Converts this codepage into its persisted numeric preference index (`0..=6`).
    #[must_use]
    pub const fn to_pref_index(self) -> u32 {
        match self {
            Self::Auto => 0,
            Self::Utf8 => 1,
            Self::Gbk => 2,
            Self::Big5 => 3,
            Self::ShiftJis => 4,
            Self::EucKr => 5,
            Self::Windows1252 => 6,
        }
    }
}

/// Single entry inside an archive, retaining raw name bytes for `< 5ms` zero-reread codepage switching.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveEntry {
    /// Stable 0-based index in the archive central directory.
    pub index: usize,
    /// Decoded normalized relative path using `/` separators (no leading/trailing `/`).
    pub path: String,
    /// Raw undecoded filename bytes from the archive header (empty if format is always UTF-8).
    #[serde(skip)]
    pub raw_name_bytes: Vec<u8>,
    /// True when the archive explicitly marked this name as UTF-8 (e.g. ZIP bit 11 or `0x7075`).
    pub name_is_utf8: bool,
    /// Whether this entry is a directory.
    pub is_dir: bool,
    /// Whether this entry is a symbolic link.
    pub is_symlink: bool,
    /// Symlink target path when `is_symlink` is true.
    pub symlink_target: Option<String>,
    /// Uncompressed size in bytes.
    pub size_bytes: u64,
    /// Compressed size in bytes when reported by the container.
    pub compressed_bytes: Option<u64>,
    /// Last modification timestamp in Unix seconds (UTC).
    pub modified_unix_secs: i64,
    /// Whether the entry payload is encrypted.
    pub is_encrypted: bool,
    /// Optional CRC-32 checksum reported by the archive header.
    pub crc32: Option<u32>,
    /// Compression method name (e.g. `"Deflate"`, `"LZMA2"`, `"Store"`).
    pub method: String,
}

impl ArchiveEntry {
    /// Returns the leaf file or directory name of this entry.
    #[must_use]
    pub fn file_name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }

    /// Returns the compression savings ratio in `0.0..=1.0` (e.g. `0.74` means 74% saved).
    #[must_use]
    pub fn savings_ratio(&self) -> Option<f32> {
        if self.is_dir || self.size_bytes == 0 {
            return None;
        }
        let comp = self.compressed_bytes?;
        let ratio = 1.0 - (comp as f64 / self.size_bytes as f64);
        Some(ratio.clamp(0.0, 1.0) as f32)
    }
}

/// Summary statistics for an opened archive.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveStats {
    pub file_count: usize,
    pub dir_count: usize,
    pub encrypted_count: usize,
    pub symlink_count: usize,
    pub total_uncompressed_bytes: u64,
    pub total_compressed_bytes: u64,
    pub archive_file_bytes: u64,
    pub is_solid: bool,
    pub has_encrypted_headers: bool,
    pub is_multi_volume: bool,
    pub volume_count: usize,
}

impl ArchiveStats {
    /// Average compression ratio `uncompressed / compressed` (returns `1.0` when empty).
    #[must_use]
    pub fn expansion_ratio(&self) -> f64 {
        let denom = self
            .total_compressed_bytes
            .max(self.archive_file_bytes)
            .max(1);
        self.total_uncompressed_bytes as f64 / denom as f64
    }

    /// Overall space savings fraction `0.0..=1.0`.
    #[must_use]
    pub fn savings_ratio(&self) -> f32 {
        if self.total_uncompressed_bytes == 0 {
            return 0.0;
        }
        let comp = if self.total_compressed_bytes > 0 {
            self.total_compressed_bytes
        } else {
            self.archive_file_bytes
        };
        (1.0 - (comp as f64 / self.total_uncompressed_bytes as f64)).clamp(0.0, 1.0) as f32
    }
}

/// Complete parsed archive directory index cached in memory and shared between NanoArchive & NanoFiles.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchiveIndex {
    pub archive_path: PathBuf,
    pub format: ArchiveFormat,
    pub detected_codepage: Codepage,
    pub active_codepage: Codepage,
    pub comment: Option<String>,
    pub volume_paths: Vec<PathBuf>,
    pub stats: ArchiveStats,
    pub entries: Vec<ArchiveEntry>,
}

/// Strategy when an extracted file already exists on disk.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ConflictPolicy {
    #[default]
    Ask,
    AutoRename,
    OverwriteAll,
    SkipExisting,
    OverwriteOlder,
}

impl ConflictPolicy {
    #[must_use]
    pub const fn from_pref_index(idx: u32) -> Self {
        match idx {
            1 => Self::AutoRename,
            2 => Self::OverwriteAll,
            3 => Self::SkipExisting,
            4 => Self::OverwriteOlder,
            _ => Self::Ask,
        }
    }
}

/// High-level extraction destination mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ExtractMode {
    #[default]
    Smart,
    Here,
    Subfolder,
    CustomDir,
}

/// Result of zero-I/O smart extraction planning.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractPlan {
    pub mode: ExtractMode,
    pub target_dir: PathBuf,
    pub creates_subfolder: bool,
    pub subfolder_name: Option<String>,
    pub effective_top_level_count: usize,
    pub ignored_junk_count: usize,
}

/// Parameters controlling an extraction job.
#[derive(Debug, Clone)]
pub struct ExtractOptions {
    pub mode: ExtractMode,
    pub dest_parent: PathBuf,
    pub conflict_policy: ConflictPolicy,
    pub codepage: Codepage,
    pub password: Option<String>,
    /// Optional subset of normalized entry paths to extract (`None` = extract all).
    pub selected_entries: Option<Vec<String>>,
    /// Strip common leading directory prefix when extracting a subtree.
    pub strip_prefix: Option<String>,
    pub ignore_os_junk: bool,
    pub zip_bomb_guard: bool,
    pub inherit_motw_zone: bool,
    pub external_7z_path: Option<PathBuf>,
}

impl ExtractOptions {
    #[must_use]
    pub fn smart(dest_parent: impl AsRef<Path>) -> Self {
        Self {
            mode: ExtractMode::Smart,
            dest_parent: dest_parent.as_ref().to_path_buf(),
            conflict_policy: ConflictPolicy::AutoRename,
            codepage: Codepage::Auto,
            password: None,
            selected_entries: None,
            strip_prefix: None,
            ignore_os_junk: true,
            zip_bomb_guard: true,
            inherit_motw_zone: true,
            external_7z_path: None,
        }
    }
}

/// Summary returned after an extraction completes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractSummary {
    pub output_dir: PathBuf,
    pub extracted_files: usize,
    pub extracted_dirs: usize,
    pub extracted_bytes: u64,
    pub skipped_conflicts: usize,
    pub blocked_symlinks: usize,
    pub blocked_unsafe_paths: usize,
    pub motw_tagged_files: usize,
}

/// Target format for creating a new archive.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompressFormat {
    #[default]
    Zip,
    SevenZ,
    Tar,
    TarGz,
    TarXz,
}

impl CompressFormat {
    #[must_use]
    pub const fn to_archive_format(self) -> ArchiveFormat {
        match self {
            Self::Zip => ArchiveFormat::Zip,
            Self::SevenZ => ArchiveFormat::SevenZ,
            Self::Tar => ArchiveFormat::Tar,
            Self::TarGz => ArchiveFormat::TarGz,
            Self::TarXz => ArchiveFormat::TarXz,
        }
    }

    #[must_use]
    pub const fn from_pref_index(idx: u32) -> Self {
        match idx {
            1 => Self::SevenZ,
            2 => Self::TarXz,
            3 => Self::TarGz,
            4 => Self::Tar,
            _ => Self::Zip,
        }
    }
}

/// 5-step compression level mapped to `MacSlider` (`0..=4`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompressLevel {
    Store = 0,
    Fast = 1,
    #[default]
    Normal = 2,
    High = 3,
    Ultra = 4,
}

impl CompressLevel {
    #[must_use]
    pub const fn from_u32(level: u32) -> Self {
        match level {
            0 => Self::Store,
            1 => Self::Fast,
            2 => Self::Normal,
            3 => Self::High,
            _ => Self::Ultra,
        }
    }

    /// Deflate level in `0..=9`.
    #[must_use]
    pub const fn deflate_level(self) -> u32 {
        match self {
            Self::Store => 0,
            Self::Fast => 1,
            Self::Normal => 6,
            Self::High => 8,
            Self::Ultra => 9,
        }
    }

    /// LZMA2 preset in `0..=9`.
    #[must_use]
    pub const fn lzma_preset(self) -> u32 {
        match self {
            Self::Store => 0,
            Self::Fast => 1,
            Self::Normal => 5,
            Self::High => 7,
            Self::Ultra => 9,
        }
    }
}

/// Encryption configuration for newly created archives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncryptionSpec {
    pub password: String,
    /// When `true` uses AES-256; when `false` uses legacy ZipCrypto (ZIP only).
    pub use_aes256: bool,
    /// Encrypt archive header/filenames (supported by 7z).
    pub encrypt_file_names: bool,
}

/// Split volume size presets.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SplitPreset {
    #[default]
    None,
    Email10Mb,
    Part100Mb,
    Cd700Mb,
    Fat32_4Gb,
    CustomBytes(u64),
}

impl SplitPreset {
    #[must_use]
    pub const fn volume_size_bytes(self) -> Option<u64> {
        match self {
            Self::None => None,
            Self::Email10Mb => Some(10 * 1024 * 1024),
            Self::Part100Mb => Some(100 * 1024 * 1024),
            Self::Cd700Mb => Some(700 * 1024 * 1024),
            Self::Fat32_4Gb => Some(4_095 * 1024 * 1024),
            Self::CustomBytes(n) if n > 0 => Some(n),
            Self::CustomBytes(_) => None,
        }
    }
}

/// Full specification for creating a new archive.
#[derive(Debug, Clone)]
pub struct CompressSpec {
    pub sources: Vec<PathBuf>,
    pub output_path: PathBuf,
    pub format: CompressFormat,
    pub level: CompressLevel,
    pub encryption: Option<EncryptionSpec>,
    pub split: SplitPreset,
    pub exclude_os_junk: bool,
    pub exclude_dev_build_dirs: bool,
    pub comment: Option<String>,
    /// Flatten source files into archive root instead of preserving parent folders.
    pub flatten_roots: bool,
}

/// In-place mutation operations on an existing archive (applied atomically via temp file).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditOperation {
    AddFiles {
        sources: Vec<PathBuf>,
        target_dir: String,
    },
    DeleteEntries {
        entry_paths: Vec<String>,
    },
    RenameEntry {
        old_path: String,
        new_path: String,
    },
    CreateDirectory {
        dir_path: String,
    },
    UpdateFileBytes {
        entry_path: String,
        source_file: PathBuf,
    },
    SetComment {
        comment: String,
    },
}

/// Kind of queued background archive task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskKind {
    Extract,
    Compress,
    Edit,
    Test,
    Convert,
}

/// Lifecycle state of a background archive task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskState {
    Queued,
    Running,
    Paused,
    Completed,
    Cancelled,
    Failed,
}

/// Real-time throttled (`50ms`) progress snapshot emitted by the task queue.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskSnapshot {
    pub task_id: u64,
    pub kind: TaskKind,
    pub title: String,
    pub subtitle: String,
    pub state: TaskState,
    pub current_entry: String,
    pub completed_bytes: u64,
    pub total_bytes: u64,
    pub completed_items: usize,
    pub total_items: usize,
    pub speed_bytes_per_sec: u64,
    pub eta_secs: Option<u64>,
    pub output_path: Option<PathBuf>,
    pub error_message: Option<String>,
}

impl TaskSnapshot {
    #[must_use]
    pub fn progress_fraction(&self) -> f32 {
        if self.state == TaskState::Completed {
            return 1.0;
        }
        if self.total_bytes > 0 {
            (self.completed_bytes as f64 / self.total_bytes as f64).clamp(0.0, 1.0) as f32
        } else if self.total_items > 0 {
            (self.completed_items as f64 / self.total_items as f64).clamp(0.0, 1.0) as f32
        } else {
            0.0
        }
    }
}

/// Per-entry integrity verification result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestIssue {
    pub entry_path: String,
    pub reason: String,
}

/// Full integrity test report returned by `test_archive`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestReport {
    pub archive_path: PathBuf,
    pub format: Option<ArchiveFormat>,
    pub total_entries: usize,
    pub tested_files: usize,
    pub total_bytes_verified: u64,
    pub elapsed_ms: u64,
    pub blocked_unsafe_paths: usize,
    pub blocked_symlinks: usize,
    pub issues: Vec<TestIssue>,
}

impl TestReport {
    #[must_use]
    pub fn is_ok(&self) -> bool {
        self.issues.is_empty()
    }
}

/// Security alert emitted when pre-extraction safety checks trigger.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SecurityAlert {
    pub archive_path: PathBuf,
    pub compressed_bytes: u64,
    pub estimated_uncompressed_bytes: u64,
    pub expansion_ratio: f64,
    pub available_disk_bytes: Option<u64>,
    pub unsafe_path_count: usize,
    pub symlink_escape_count: usize,
    pub reason: String,
}

/// Status of an optional external 7-Zip executable probe for edge-case containers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalCodecStatus {
    pub detected_path: Option<PathBuf>,
    pub version_hint: Option<String>,
    pub available: bool,
}

/// Supported Windows file association status for one extension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssocExtensionStatus {
    pub extension: String,
    pub prog_id: String,
    pub registered_open_with: bool,
    pub is_user_default: bool,
}

/// Unified error type across all `shell-archive` modules.
#[derive(Debug)]
pub enum ArchiveError {
    Io(io::Error),
    UnsupportedFormat(String),
    PasswordRequired,
    WrongPassword,
    MissingVolume {
        missing_file: String,
        found_count: usize,
    },
    SecurityBlocked(Box<SecurityAlert>),
    ZipSlipBlocked(String),
    Cancelled,
    CorruptArchive(String),
    ExternalBackendRequired(String),
    Other(String),
}

impl fmt::Display for ArchiveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "I/O error: {err}"),
            Self::UnsupportedFormat(msg) => write!(f, "unsupported archive format: {msg}"),
            Self::PasswordRequired => write!(f, "archive requires a password"),
            Self::WrongPassword => write!(f, "incorrect archive password"),
            Self::MissingVolume {
                missing_file,
                found_count,
            } => write!(
                f,
                "missing archive volume `{missing_file}` (found {found_count} parts)"
            ),
            Self::SecurityBlocked(alert) => write!(f, "security guard blocked: {}", alert.reason),
            Self::ZipSlipBlocked(path) => write!(f, "unsafe archive entry path blocked: {path}"),
            Self::Cancelled => write!(f, "archive operation cancelled"),
            Self::CorruptArchive(msg) => write!(f, "corrupt archive: {msg}"),
            Self::ExternalBackendRequired(msg) => write!(f, "external decoder required: {msg}"),
            Self::Other(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for ArchiveError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<io::Error> for ArchiveError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

pub type ArchiveResult<T> = Result<T, ArchiveError>;
