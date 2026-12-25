//! Pure projection, mapping, and formatting helpers converting `shell-archive` domain
//! structures into `feat-archive::ui` view-model states.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use nano_i18n::UiLocale;
use shell_archive::{
    ArchiveEntry, ArchiveIndex, Codepage, CompressFormat, EncryptionSpec, SplitPreset,
    TaskSnapshot, TaskState,
};

use crate::ui::{
    ArchiveCodepageOption, ArchiveEntryKind, ArchiveEntryRow, ArchiveFormatPreset,
    ArchiveQueueCard, ArchiveQuickFilter, ArchiveSortDir, ArchiveSortField, ArchiveSplitPreset,
    ArchiveTabState, ArchiveTaskStatus, ArchiveTreeNode, format_bytes,
};

pub(super) fn ui_to_engine_codepage(cp: ArchiveCodepageOption) -> Codepage {
    match cp {
        ArchiveCodepageOption::Auto => Codepage::Auto,
        ArchiveCodepageOption::Utf8 => Codepage::Utf8,
        ArchiveCodepageOption::Gbk => Codepage::Gbk,
        ArchiveCodepageOption::Big5 => Codepage::Big5,
        ArchiveCodepageOption::ShiftJis => Codepage::ShiftJis,
        ArchiveCodepageOption::EucKr => Codepage::EucKr,
        ArchiveCodepageOption::Windows1252 => Codepage::Windows1252,
    }
}

pub(super) fn engine_to_ui_codepage(cp: Codepage) -> ArchiveCodepageOption {
    match cp {
        Codepage::Auto => ArchiveCodepageOption::Auto,
        Codepage::Utf8 => ArchiveCodepageOption::Utf8,
        Codepage::Gbk => ArchiveCodepageOption::Gbk,
        Codepage::Big5 => ArchiveCodepageOption::Big5,
        Codepage::ShiftJis => ArchiveCodepageOption::ShiftJis,
        Codepage::EucKr => ArchiveCodepageOption::EucKr,
        Codepage::Windows1252 => ArchiveCodepageOption::Windows1252,
    }
}

pub(super) fn ui_to_compress_format(fmt: ArchiveFormatPreset) -> CompressFormat {
    match fmt {
        ArchiveFormatPreset::Zip => CompressFormat::Zip,
        ArchiveFormatPreset::SevenZ => CompressFormat::SevenZ,
        ArchiveFormatPreset::TarXz => CompressFormat::TarXz,
        ArchiveFormatPreset::TarGz => CompressFormat::TarGz,
    }
}

pub(super) fn ui_to_split_preset(sp: ArchiveSplitPreset) -> SplitPreset {
    match sp {
        ArchiveSplitPreset::None => SplitPreset::None,
        ArchiveSplitPreset::Mb10 => SplitPreset::Email10Mb,
        ArchiveSplitPreset::Mb100 => SplitPreset::Part100Mb,
        ArchiveSplitPreset::Mb700 => SplitPreset::Cd700Mb,
        ArchiveSplitPreset::Gb4 => SplitPreset::Fat32_4Gb,
    }
}

pub(super) fn pref_to_ui_format(idx: u32) -> ArchiveFormatPreset {
    match idx {
        1 => ArchiveFormatPreset::SevenZ,
        2 => ArchiveFormatPreset::TarXz,
        3 => ArchiveFormatPreset::TarGz,
        _ => ArchiveFormatPreset::Zip,
    }
}

pub(super) fn file_name_str(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| path.display().to_string())
}

/// Computes a clean default archive stem from a source path: preserves full directory names
/// (e.g. `release.1.2`) and uses `file_stem` for regular files.
pub fn default_archive_stem_for_source(path: &Path) -> String {
    let raw = if path.is_dir() {
        path.file_name()
    } else {
        path.file_stem().or_else(|| path.file_name())
    };
    raw.map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Archive".to_owned())
}

/// Strips redundant archive extensions (such as `.7z`, `.zip`, `.tar.gz`, `.tar.xz`, `.tar`)
/// from a user-typed output name so creating a `.7z` archive never produces `foo.7z.7z` or
/// `foo.zip.7z`.
pub fn sanitize_output_stem(raw: &str, target_ext: &str) -> String {
    let mut name = raw.trim().trim_end_matches(['.', ' ']).to_owned();
    let target_suffix = format!(".{}", target_ext.trim_start_matches('.').to_ascii_lowercase());
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(&target_suffix) {
        name.truncate(name.len() - target_suffix.len());
    } else {
        const KNOWN_CREATE_SUFFIXES: [&str; 7] = [
            ".tar.xz", ".tar.gz", ".tar.zst", ".tar.bz2", ".zip", ".7z", ".tar",
        ];
        for suffix in KNOWN_CREATE_SUFFIXES {
            if lower.ends_with(suffix) {
                name.truncate(name.len() - suffix.len());
                break;
            }
        }
    }
    let cleaned = name.trim().trim_end_matches('.');
    if cleaned.is_empty() {
        "Archive".to_owned()
    } else {
        cleaned.to_owned()
    }
}

pub(super) fn next_free_archive_path(parent: &Path, stem: &str, ext: &str) -> PathBuf {
    let first = parent.join(format!("{stem}.{ext}"));
    if !first.exists() {
        return first;
    }
    for n in 2..=999 {
        let cand = parent.join(format!("{stem} ({n}).{ext}"));
        if !cand.exists() {
            return cand;
        }
    }
    parent.join(format!("{stem}_new.{ext}"))
}

pub(super) fn build_tab_from_index(id: u64, index: &ArchiveIndex) -> ArchiveTabState {
    ArchiveTabState {
        id,
        title: file_name_str(&index.archive_path),
        archive_path: index.archive_path.to_string_lossy().into_owned(),
        format_badge: index.format.badge().to_owned(),
        encryption_badge: (index.stats.encrypted_count > 0 || index.stats.has_encrypted_headers)
            .then(|| "AES-256".to_owned()),
        current_dir: String::new(),
        codepage: engine_to_ui_codepage(index.active_codepage),
        detected_codepage_label: index.detected_codepage.label().to_owned(),
        entries: build_entry_rows(index),
        tree_nodes: build_tree_nodes(index),
        selected_ids: Vec::new(),
        focused_index: None,
        quick_filter: ArchiveQuickFilter::All,
        sort_field: ArchiveSortField::Name,
        sort_dir: ArchiveSortDir::Asc,
        scroll_offset: 0.0,
        total_uncompressed: index.stats.total_uncompressed_bytes,
        total_packed: index
            .stats
            .total_compressed_bytes
            .max(index.stats.archive_file_bytes),
        is_readonly: !index.format.supports_in_place_edit(),
        missing_volume: None,
    }
}

pub(super) fn build_entry_rows(index: &ArchiveIndex) -> Vec<ArchiveEntryRow> {
    let mut rows = Vec::with_capacity(index.entries.len());
    let mut seen_dirs: BTreeSet<String> = BTreeSet::new();
    for entry in &index.entries {
        if entry.is_dir {
            seen_dirs.insert(entry.path.clone());
        }
        rows.push(map_entry_row(entry));
    }
    let mut implicit_dirs: BTreeSet<String> = BTreeSet::new();
    for entry in &index.entries {
        let mut cur = entry.path.as_str();
        while let Some((parent, _)) = cur.rsplit_once('/') {
            if !parent.is_empty() && !seen_dirs.contains(parent) {
                implicit_dirs.insert(parent.to_owned());
            }
            cur = parent;
        }
    }
    for dir in implicit_dirs {
        let (parent_dir, name) = split_parent_name(&dir);
        rows.push(ArchiveEntryRow {
            id: format!("dir:{dir}"),
            name,
            full_path: dir,
            parent_dir,
            is_dir: true,
            size_bytes: 0,
            packed_bytes: 0,
            modified_epoch: 0,
            modified_label: String::new(),
            encrypted: false,
            kind: ArchiveEntryKind::Folder,
            crc32: None,
        });
    }
    rows
}

fn map_entry_row(entry: &ArchiveEntry) -> ArchiveEntryRow {
    let (parent_dir, name) = split_parent_name(&entry.path);
    ArchiveEntryRow {
        id: format!("e{}:{}", entry.index, entry.path),
        kind: if entry.is_dir {
            ArchiveEntryKind::Folder
        } else {
            classify_entry_kind(&name)
        },
        name,
        full_path: entry.path.clone(),
        parent_dir,
        is_dir: entry.is_dir,
        size_bytes: entry.size_bytes,
        packed_bytes: entry.compressed_bytes.unwrap_or(entry.size_bytes),
        modified_epoch: entry.modified_unix_secs,
        modified_label: format_unix_date(entry.modified_unix_secs),
        encrypted: entry.is_encrypted,
        crc32: entry.crc32,
    }
}

pub(super) fn build_tree_nodes(index: &ArchiveIndex) -> Vec<ArchiveTreeNode> {
    let mut dir_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut dir_children: BTreeSet<String> = BTreeSet::new();
    let mut root_count = 0usize;
    for entry in &index.entries {
        if !entry.is_dir {
            let (parent, _) = split_parent_name(&entry.path);
            if parent.is_empty() {
                root_count += 1;
            } else {
                *dir_counts.entry(parent).or_insert(0) += 1;
            }
        }
        let mut cur = if entry.is_dir {
            entry.path.as_str()
        } else {
            entry.path.rsplit_once('/').map_or("", |(p, _)| p)
        };
        while !cur.is_empty() {
            dir_counts.entry(cur.to_owned()).or_insert(0);
            if let Some((parent, _)) = cur.rsplit_once('/') {
                dir_children.insert(parent.to_owned());
                cur = parent;
            } else {
                dir_children.insert(String::new());
                break;
            }
        }
    }
    let mut nodes = vec![ArchiveTreeNode {
        path: String::new(),
        name: file_name_str(&index.archive_path),
        depth: 0,
        expanded: true,
        has_children: !dir_counts.is_empty(),
        item_count: root_count,
    }];
    for (dir, count) in dir_counts {
        let depth = (dir.matches('/').count() + 1) as u16;
        let name = dir.rsplit('/').next().unwrap_or(&dir).to_owned();
        nodes.push(ArchiveTreeNode {
            has_children: dir_children.contains(&dir),
            path: dir,
            name,
            depth,
            expanded: depth <= 1,
            item_count: count,
        });
    }
    nodes
}

fn split_parent_name(path: &str) -> (String, String) {
    match path.rsplit_once('/') {
        Some((p, n)) => (p.to_owned(), n.to_owned()),
        None => (String::new(), path.to_owned()),
    }
}

fn classify_entry_kind(name: &str) -> ArchiveEntryKind {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "ico" => ArchiveEntryKind::Image,
        "rs" | "ts" | "tsx" | "js" | "jsx" | "py" | "c" | "cpp" | "h" | "go" | "java" | "json"
        | "toml" | "yaml" | "yml" | "xml" | "html" | "css" | "sh" | "ps1" => ArchiveEntryKind::Code,
        "txt" | "md" | "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "csv" | "log" => {
            ArchiveEntryKind::Document
        }
        "mp3" | "wav" | "flac" | "ogg" | "m4a" => ArchiveEntryKind::Audio,
        "mp4" | "mkv" | "avi" | "mov" | "webm" => ArchiveEntryKind::Video,
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "zst" | "bz2" => ArchiveEntryKind::Archive,
        "exe" | "msi" | "bat" | "cmd" | "dll" => ArchiveEntryKind::Executable,
        _ => ArchiveEntryKind::Other,
    }
}

pub(super) fn is_image_ext(name: &str) -> bool {
    matches!(classify_entry_kind(name), ArchiveEntryKind::Image)
}

pub(super) fn guess_mime_label(name: &str) -> &'static str {
    match classify_entry_kind(name) {
        ArchiveEntryKind::Image => "Image",
        ArchiveEntryKind::Code => "Source Code",
        ArchiveEntryKind::Document => "Document",
        ArchiveEntryKind::Audio => "Audio",
        ArchiveEntryKind::Video => "Video",
        ArchiveEntryKind::Archive => "Nested Archive",
        ArchiveEntryKind::Executable => "Executable",
        _ => "Binary / Data",
    }
}

pub(super) fn build_quick_look_preview(bytes: &[u8], is_image: bool) -> String {
    if is_image {
        return format!(
            "Image preview ({} bytes in memory — zero temp files written).",
            bytes.len()
        );
    }
    let slice = &bytes[..bytes.len().min(64 * 1024)];
    if !slice.contains(&0)
        && let Ok(text) = std::str::from_utf8(slice)
    {
        return text.to_owned();
    }
    let mut hex = String::from("Binary preview (first 128 bytes):\n");
    for (idx, chunk) in slice.iter().take(128).collect::<Vec<_>>().chunks(16).enumerate() {
        hex.push_str(&format!("{:04X}: ", idx * 16));
        for b in chunk {
            hex.push_str(&format!("{b:02X} "));
        }
        hex.push('\n');
    }
    hex
}

pub(super) fn map_task_to_card(snap: &TaskSnapshot) -> ArchiveQueueCard {
    ArchiveQueueCard {
        task_id: snap.task_id,
        title: snap.title.clone(),
        detail: if snap.current_entry.is_empty() {
            snap.subtitle.clone()
        } else {
            snap.current_entry.clone()
        },
        progress: snap.progress_fraction(),
        speed_label: format_speed(snap.speed_bytes_per_sec),
        eta_label: format_eta(snap.eta_secs, UiLocale::ZhCn),
        status: match snap.state {
            TaskState::Queued => ArchiveTaskStatus::Queued,
            TaskState::Running => ArchiveTaskStatus::Running,
            TaskState::Paused => ArchiveTaskStatus::Paused,
            TaskState::Completed => ArchiveTaskStatus::Completed,
            TaskState::Cancelled | TaskState::Failed => ArchiveTaskStatus::Failed,
        },
        output_dir: snap
            .output_path
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default(),
        error_message: snap.error_message.clone(),
    }
}

pub(super) fn format_speed(bytes_per_sec: u64) -> String {
    if bytes_per_sec == 0 {
        String::new()
    } else {
        format!("{}/s", format_bytes(bytes_per_sec))
    }
}

pub(super) fn format_eta(eta_secs: Option<u64>, locale: UiLocale) -> String {
    let Some(secs) = eta_secs else {
        return String::new();
    };
    if secs == 0 {
        return if locale.is_chinese() {
            "已完成".into()
        } else {
            "Done".into()
        };
    }
    let mins = secs / 60;
    let rem = secs % 60;
    format!("{mins:02}:{rem:02}")
}

fn format_unix_date(secs: i64) -> String {
    if secs <= 0 {
        return String::new();
    }
    if let Some((year, month, day, _, _)) = shell_win32::unix_secs_to_local_datetime(secs) {
        return format!("{year:04}/{month:02}/{day:02}");
    }
    let days = secs.div_euclid(86_400) + 719_468;
    let era = days.div_euclid(146_097);
    let doe = days - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let year = y + i64::from(m <= 2);
    format!("{year:04}/{m:02}/{d:02}")
}

pub(super) fn path_size_hint(path: &Path) -> u64 {
    std::fs::metadata(path).map_or(0, |m| m.len())
}

pub(super) fn build_encryption_spec(
    password: &str,
    use_aes256: bool,
    encrypt_file_names: bool,
) -> Option<EncryptionSpec> {
    if password.is_empty() {
        None
    } else {
        Some(EncryptionSpec {
            password: password.to_owned(),
            use_aes256,
            encrypt_file_names,
        })
    }
}
