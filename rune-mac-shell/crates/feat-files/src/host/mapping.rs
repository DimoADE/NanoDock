//! Pure model mapping between `shell-files` data types and `feat-files::ui` view models.

use std::path::{Path, PathBuf};

use nano_i18n::UiLocale;
use rune::Pixels;
use shell_files::{
    BrowseLocation, CloudFileState, FileEntry, FileKind, KnownFolderInfo, KnownFolderKind,
    NETWORK_LOCATION_URI, PreviewContent, ShelfItem, TransferKind, TransferProgress, VcsFileStatus,
    VolumeInfo, VolumeKind, unc_server_name,
};
use shell_ui::i18n::files::files_strings;

use crate::ui::{
    FilesBreadcrumbItem, FilesCloudState, FilesDiskUsage, FilesEntryIconKind, FilesEntryItem,
    FilesShelfItem, FilesSidebarEntry, FilesSidebarIcon, FilesSidebarSectionKind,
    FilesTransferFailureItem, FilesTransferStatus, FilesVcsStatus, LockingProcessInfo,
    QuickLookPreviewKind,
};

/// Maps `FileKind` + lowercase extension onto a semantic UI icon category.
#[must_use]
pub fn map_entry_icon_kind(kind: FileKind, extension: &str) -> FilesEntryIconKind {
    if kind == FileKind::Directory {
        return FilesEntryIconKind::Folder;
    }
    let ext = extension.to_ascii_lowercase();
    match ext.as_str() {
        "dmg" | "iso" | "img" | "vhd" | "vhdx" | "wim" | "esd" => FilesEntryIconKind::DiskImage,
        "lnk" | "url" | "desktop" | "webloc" => FilesEntryIconKind::Shortcut,
        "pdf" => FilesEntryIconKind::Pdf,
        "doc" | "docx" | "docm" | "odt" | "rtf" | "pages" | "wps" => FilesEntryIconKind::Word,
        "xls" | "xlsx" | "xlsm" | "xlsb" | "ods" | "csv" | "tsv" | "numbers" | "et" => {
            FilesEntryIconKind::Spreadsheet
        }
        "ppt" | "pptx" | "pptm" | "odp" | "key" | "dps" => FilesEntryIconKind::Presentation,
        "md" | "mdx" | "markdown" | "rst" | "adoc" => FilesEntryIconKind::Markdown,
        "txt" | "log" | "nfo" | "readme" | "license" | "srt" | "vtt" | "ass" | "sub" => {
            FilesEntryIconKind::Text
        }
        "json" | "jsonc" | "json5" | "toml" | "yaml" | "yml" | "ini" | "cfg" | "conf" | "env"
        | "properties" | "plist" | "reg" | "editorconfig" | "gitignore" | "lock" => {
            FilesEntryIconKind::Config
        }
        "html" | "htm" | "xhtml" | "css" | "scss" | "sass" | "less" | "xml" | "xsl" | "wasm" => {
            FilesEntryIconKind::Web
        }
        "sh" | "bash" | "zsh" | "fish" | "ps1" | "psm1" | "psd1" | "bat" | "cmd" | "vbs"
        | "awk" | "sed" => FilesEntryIconKind::Script,
        "db" | "sqlite" | "sqlite3" | "sql" | "mdb" | "accdb" | "parquet" | "duckdb" => {
            FilesEntryIconKind::Database
        }
        "ttf" | "otf" | "woff" | "woff2" | "eot" | "fon" => FilesEntryIconKind::Font,
        "svg" | "ai" | "eps" | "fig" | "sketch" | "xd" | "cdr" | "psd" | "xcf" => {
            FilesEntryIconKind::Vector
        }
        "msi" | "msix" | "msixbundle" | "appx" | "appxbundle" | "pkg" | "deb" | "rpm" | "apk"
        | "ipa" | "nupkg" | "vsix" => FilesEntryIconKind::Installer,
        "epub" | "mobi" | "azw" | "azw3" | "fb2" | "djvu" | "cbz" | "cbr" => {
            FilesEntryIconKind::Book
        }
        "rs" | "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "py" | "pyw" | "go" | "c" | "h"
        | "cpp" | "cc" | "cxx" | "hpp" | "hxx" | "cs" | "java" | "kt" | "kts" | "swift" | "rb"
        | "php" | "lua" | "zig" | "dart" | "scala" | "r" | "m" | "mm" | "vue" | "svelte"
        | "gradle" | "cmake" | "dockerfile" | "makefile" | "proto" | "graphql" | "gql" | "tf"
        | "hcl" | "nix" | "ex" | "exs" | "erl" | "hs" | "ml" | "clj" | "groovy" | "perl"
        | "pl" | "asm" | "s" => FilesEntryIconKind::Code,
        _ => match kind {
            FileKind::Directory => FilesEntryIconKind::Folder,
            FileKind::Archive => FilesEntryIconKind::Archive,
            FileKind::Code => FilesEntryIconKind::Code,
            FileKind::Image => FilesEntryIconKind::Image,
            FileKind::Audio => FilesEntryIconKind::Audio,
            FileKind::Video => FilesEntryIconKind::Video,
            FileKind::Application => FilesEntryIconKind::Executable,
            FileKind::Symlink => FilesEntryIconKind::Shortcut,
            FileKind::Document | FileKind::Regular | FileKind::Other => {
                FilesEntryIconKind::Document
            }
        },
    }
}

/// Formats a byte count into concise human-readable storage units (`--`, `B`, `KB`, `MB`, `GB`).
#[must_use]
pub fn format_file_size(bytes: Option<u64>) -> String {
    let Some(b) = bytes else {
        return "--".to_owned();
    };
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;
    let f = b as f64;
    if f >= TB {
        format!("{:.2} TB", f / TB)
    } else if f >= GB {
        format!("{:.1} GB", f / GB)
    } else if f >= MB {
        format!("{:.1} MB", f / MB)
    } else if f >= KB {
        format!("{:.0} KB", (f / KB).max(1.0))
    } else {
        format!("{b} B")
    }
}

/// Formats a Unix timestamp (seconds since 1970-01-01 UTC) into local `YYYY/MM/DD HH:MM`.
#[must_use]
pub fn format_unix_timestamp(unix_secs: i64) -> String {
    if unix_secs <= 0 {
        return "--".to_owned();
    }
    let (year, month, day, hour, min) =
        if let Some((y, m, d, hh, mm)) = shell_win32::unix_secs_to_local_datetime(unix_secs) {
            (i64::from(y), u32::from(m), u32::from(d), u32::from(hh), u32::from(mm))
        } else {
            let secs_per_day: i64 = 86_400;
            let days = unix_secs.div_euclid(secs_per_day);
            let rem = unix_secs.rem_euclid(secs_per_day);
            let hour = (rem / 3_600) as u32;
            let min = ((rem % 3_600) / 60) as u32;
            let (year, month, day) = civil_from_days(days);
            (year, month, day, hour, min)
        };
    if (0..=9999).contains(&year) {
        let y = year as u32;
        let buf = [
            b'0' + (y / 1000) as u8,
            b'0' + ((y / 100) % 10) as u8,
            b'0' + ((y / 10) % 10) as u8,
            b'0' + (y % 10) as u8,
            b'/',
            b'0' + (month / 10) as u8,
            b'0' + (month % 10) as u8,
            b'/',
            b'0' + (day / 10) as u8,
            b'0' + (day % 10) as u8,
            b' ',
            b'0' + (hour / 10) as u8,
            b'0' + (hour % 10) as u8,
            b':',
            b'0' + (min / 10) as u8,
            b'0' + (min % 10) as u8,
        ];
        return String::from_utf8(buf.to_vec()).unwrap_or_default();
    }
    format!("{year:04}/{month:02}/{day:02} {hour:02}:{min:02}")
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    (year, m as u32, d as u32)
}

#[must_use]
pub fn display_name_for_entry(entry: &FileEntry, show_extensions: bool) -> String {
    if show_extensions || entry.is_dir || entry.extension.is_empty() {
        return entry.name.clone();
    }
    let suffix_len = entry.extension.len() + 1;
    if entry.name.len() > suffix_len {
        let split_at = entry.name.len() - suffix_len;
        if entry.name.as_bytes()[split_at] == b'.'
            && entry.name[split_at + 1..].eq_ignore_ascii_case(&entry.extension)
        {
            return entry.name[..split_at].to_owned();
        }
    }
    entry.name.clone()
}

#[must_use]
pub fn kind_label_for_entry(entry: &FileEntry, locale: UiLocale) -> String {
    let s = files_strings(locale);
    if entry.is_dir {
        return s.kind_folder.to_owned();
    }
    let ext = entry.extension.as_str();
    if matches!(ext, "dmg" | "iso" | "img") {
        return s.kind_disk_image.to_owned();
    }
    match entry.kind {
        FileKind::Directory => s.kind_folder.to_owned(),
        FileKind::Archive => s.kind_archive.to_owned(),
        FileKind::Symlink => s.kind_symlink.to_owned(),
        FileKind::Image => ext_or(ext, s.kind_image),
        FileKind::Code => ext_or(ext, s.kind_code),
        FileKind::Audio | FileKind::Video | FileKind::Application if !ext.is_empty() => {
            ext.to_ascii_uppercase()
        }
        FileKind::Document => match ext {
            "pdf" => "PDF".to_owned(),
            "md" | "markdown" | "mdx" => "Markdown".to_owned(),
            _ => ext_or(ext, s.kind_document),
        },
        _ => ext_or(ext, s.kind_document),
    }
}

fn ext_or(ext: &str, fallback: &str) -> String {
    if ext.is_empty() {
        fallback.to_owned()
    } else {
        ext.to_ascii_uppercase()
    }
}

fn map_cloud_state(state: CloudFileState) -> FilesCloudState {
    match state {
        CloudFileState::Local => FilesCloudState::Local,
        CloudFileState::OnlineOnly => FilesCloudState::OnlineOnly,
        CloudFileState::LocallyAvailable => FilesCloudState::LocallyAvailable,
        CloudFileState::Pinned => FilesCloudState::Pinned,
        CloudFileState::Syncing => FilesCloudState::Syncing,
        CloudFileState::Error => FilesCloudState::Error,
    }
}

fn map_vcs_status(status: VcsFileStatus) -> FilesVcsStatus {
    match status {
        VcsFileStatus::None => FilesVcsStatus::None,
        VcsFileStatus::Modified => FilesVcsStatus::Modified,
        VcsFileStatus::Added => FilesVcsStatus::Added,
        VcsFileStatus::Untracked => FilesVcsStatus::Untracked,
        VcsFileStatus::Deleted => FilesVcsStatus::Deleted,
        VcsFileStatus::Ignored => FilesVcsStatus::Ignored,
        VcsFileStatus::Conflict => FilesVcsStatus::Conflict,
        VcsFileStatus::Clean => FilesVcsStatus::Clean,
    }
}

/// Converts a `shell_files::FileEntry` into a pure UI `FilesEntryItem`.
#[must_use]
pub fn map_file_entry(
    entry: &FileEntry,
    locale: UiLocale,
    show_extensions: bool,
    thumbnail: Option<Pixels>,
) -> FilesEntryItem {
    FilesEntryItem {
        id: entry.id.clone(),
        path: entry.path.to_string_lossy().into_owned(),
        name: entry.name.clone(),
        display_name: display_name_for_entry(entry, show_extensions),
        kind_label: kind_label_for_entry(entry, locale),
        size_label: format_file_size(entry.size_bytes),
        modified_label: format_unix_timestamp(entry.modified_unix_secs),
        is_dir: entry.is_dir,
        is_archive: entry.is_archive,
        is_hidden: entry.is_hidden,
        depth: entry.depth,
        expanded: entry.expanded,
        has_children: entry.has_children,
        icon_kind: map_entry_icon_kind(entry.kind, &entry.extension),
        thumbnail,
        cloud_state: map_cloud_state(entry.cloud_state),
        link_target: entry.link_target.clone(),
        vcs_status: map_vcs_status(entry.vcs_status),
        tag_ids: entry.tags.clone(),
        match_spans: entry
            .match_spans
            .iter()
            .map(|sp| (sp.start, sp.end))
            .collect(),
        content_snippet: entry.content_snippet.clone(),
        parent_location: None,
    }
}

/// Builds clickable bottom-bar breadcrumbs for a local folder, virtual archive URI, or search root.
#[must_use]
pub fn build_breadcrumbs(location: &BrowseLocation, locale: UiLocale) -> Vec<FilesBreadcrumbItem> {
    let s = files_strings(locale);
    match location {
        BrowseLocation::Home => Vec::new(),
        BrowseLocation::Network => vec![FilesBreadcrumbItem {
            label: s.section_network.to_owned(),
            path: NETWORK_LOCATION_URI.to_owned(),
            is_archive_root: false,
        }],
        BrowseLocation::Local(path) => build_local_breadcrumbs(path, s.section_network),
        BrowseLocation::Archive(uri) => {
            let mut items = build_local_breadcrumbs(&uri.archive_path, s.section_network);
            if let Some(last) = items.last_mut() {
                last.is_archive_root = true;
            }
            let mut acc = uri.archive_path.clone();
            for seg in uri.inner_path.split('/').filter(|s| !s.is_empty()) {
                acc = acc.join(seg);
                items.push(FilesBreadcrumbItem {
                    label: seg.to_owned(),
                    path: acc.to_string_lossy().into_owned(),
                    is_archive_root: false,
                });
            }
            items
        }
        BrowseLocation::Remote(uri) => {
            let mut items = vec![FilesBreadcrumbItem {
                label: format!("{}://{}", uri.protocol.scheme(), uri.host),
                path: uri.display_uri(),
                is_archive_root: false,
            }];
            let mut acc = String::new();
            for seg in uri.path.split('/').filter(|seg| !seg.is_empty()) {
                acc.push('/');
                acc.push_str(seg);
                let seg_uri = shell_files::RemoteUri::new(
                    uri.connection_id.clone(),
                    uri.protocol,
                    uri.host.clone(),
                    uri.port,
                    &acc,
                );
                items.push(FilesBreadcrumbItem {
                    label: seg.to_owned(),
                    path: seg_uri.display_uri(),
                    is_archive_root: false,
                });
            }
            items
        }
        BrowseLocation::Portable(uri) => vec![FilesBreadcrumbItem {
            label: uri.device_name.clone(),
            path: uri.display_uri(),
            is_archive_root: false,
        }],
        BrowseLocation::TagFilter { tag_id } => vec![FilesBreadcrumbItem {
            label: tag_id.clone(),
            path: format!("{}{tag_id}", shell_files::TAG_LOCATION_PREFIX),
            is_archive_root: false,
        }],
        BrowseLocation::SearchResults { root, query } => {
            let mut items = build_local_breadcrumbs(root, s.section_network);
            items.push(FilesBreadcrumbItem {
                label: format!("{}: {query}", s.search_placeholder),
                path: root.to_string_lossy().into_owned(),
                is_archive_root: false,
            });
            items
        }
        BrowseLocation::GlobalSearch { query } => vec![FilesBreadcrumbItem {
            label: format!("{}: {query}", s.search_placeholder),
            path: format!("{}{query}", shell_files::GLOBAL_SEARCH_PREFIX),
            is_archive_root: false,
        }],
    }
}

fn build_local_breadcrumbs(path: &Path, network_label: &str) -> Vec<FilesBreadcrumbItem> {
    let raw = path.to_string_lossy().replace('/', "\\");
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if let Some(unc_body) = trimmed.strip_prefix("\\\\") {
        let mut out = vec![FilesBreadcrumbItem {
            label: network_label.to_owned(),
            path: NETWORK_LOCATION_URI.to_owned(),
            is_archive_root: false,
        }];
        let mut acc = String::from("\\\\");
        for (idx, part) in unc_body.split('\\').filter(|s| !s.is_empty()).enumerate() {
            if idx > 0 {
                acc.push('\\');
            }
            acc.push_str(part);
            out.push(FilesBreadcrumbItem {
                label: part.to_owned(),
                path: acc.clone(),
                is_archive_root: false,
            });
        }
        return out;
    }

    let mut out = Vec::new();
    let mut acc = PathBuf::new();
    for comp in Path::new(trimmed).components() {
        use std::path::Component;
        match comp {
            Component::Prefix(p) => {
                let label = p.as_os_str().to_string_lossy().into_owned();
                acc.push(&label);
                acc.push("\\");
                out.push(FilesBreadcrumbItem {
                    label,
                    path: acc.to_string_lossy().into_owned(),
                    is_archive_root: false,
                });
            }
            Component::RootDir if out.is_empty() => {
                acc.push("\\");
                out.push(FilesBreadcrumbItem {
                    label: "\\".to_owned(),
                    path: "\\".to_owned(),
                    is_archive_root: false,
                });
            }
            Component::Normal(seg) => {
                acc.push(seg);
                out.push(FilesBreadcrumbItem {
                    label: seg.to_string_lossy().into_owned(),
                    path: acc.to_string_lossy().into_owned(),
                    is_archive_root: false,
                });
            }
            _ => {}
        }
    }
    out
}

/// Builds the 4-group NanoFiles sidebar (`Bookmarks`, `Cloud`, `Locations`, `Network`).
#[must_use]
pub fn build_sidebar_entries(
    known_folders: &[KnownFolderInfo],
    volumes: &[VolumeInfo],
    custom_bookmarks: &[String],
    locale: UiLocale,
) -> Vec<FilesSidebarEntry> {
    let s = files_strings(locale);
    let mut items = Vec::with_capacity(known_folders.len() + volumes.len() + custom_bookmarks.len());

    for kf in known_folders {
        let (label, icon) = match kf.kind {
            KnownFolderKind::Desktop => (s.folder_desktop, FilesSidebarIcon::Desktop),
            KnownFolderKind::Downloads => (s.folder_downloads, FilesSidebarIcon::Downloads),
            KnownFolderKind::Documents => (s.folder_documents, FilesSidebarIcon::Documents),
            KnownFolderKind::Pictures => (s.folder_pictures, FilesSidebarIcon::Pictures),
            KnownFolderKind::Music => (s.folder_music, FilesSidebarIcon::Music),
            KnownFolderKind::Videos => (s.folder_videos, FilesSidebarIcon::Videos),
            KnownFolderKind::Home => (s.folder_home, FilesSidebarIcon::Home),
            KnownFolderKind::RecycleBin => (s.folder_trash, FilesSidebarIcon::Trash),
        };
        items.push(FilesSidebarEntry {
            id: format!("kf-{}", kf.id),
            path: kf.path.to_string_lossy().into_owned(),
            label: label.to_owned(),
            icon,
            section: FilesSidebarSectionKind::Bookmarks,
            badge: None,
            disk_usage: None,
        });
    }

    for (idx, bm) in custom_bookmarks.iter().enumerate() {
        let trimmed = bm.trim();
        if trimmed.is_empty() {
            continue;
        }
        let label = Path::new(trimmed)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| trimmed.to_owned());
        items.push(FilesSidebarEntry {
            id: format!("custom-bm-{idx}"),
            path: trimmed.to_owned(),
            label,
            icon: FilesSidebarIcon::Folder,
            section: FilesSidebarSectionKind::Bookmarks,
            badge: None,
            disk_usage: None,
        });
    }

    items.push(FilesSidebarEntry {
        id: "net-root".to_owned(),
        path: NETWORK_LOCATION_URI.to_owned(),
        label: s.section_network.to_owned(),
        icon: FilesSidebarIcon::Network,
        section: FilesSidebarSectionKind::Network,
        badge: None,
        disk_usage: None,
    });

    for vol in volumes {
        let (section, icon, kind_badge) = match vol.kind {
            VolumeKind::CloudDrive => (FilesSidebarSectionKind::Cloud, FilesSidebarIcon::Cloud, None),
            VolumeKind::Network => (FilesSidebarSectionKind::Network, FilesSidebarIcon::Network, None),
            VolumeKind::Removable | VolumeKind::Optical => (
                FilesSidebarSectionKind::Locations,
                FilesSidebarIcon::RemovableDrive,
                None,
            ),
            VolumeKind::WslDistro => (
                FilesSidebarSectionKind::Locations,
                FilesSidebarIcon::WslLinux,
                Some(s.wsl_badge.to_owned()),
            ),
            VolumeKind::PortableDevice => (
                FilesSidebarSectionKind::Locations,
                FilesSidebarIcon::PortableDevice,
                Some(s.portable_badge.to_owned()),
            ),
            VolumeKind::LocalFixed => (
                FilesSidebarSectionKind::Locations,
                FilesSidebarIcon::HardDrive,
                None,
            ),
        };
        let badge = (vol.total_bytes > 0)
            .then(|| format_file_size(Some(vol.free_bytes)))
            .or(kind_badge);
        let disk_usage = (vol.total_bytes > 0).then(|| {
            let used = vol.total_bytes.saturating_sub(vol.free_bytes);
            FilesDiskUsage {
                total_bytes: vol.total_bytes,
                free_bytes: vol.free_bytes,
                summary_label: format!(
                    "{} {} / {}",
                    s.disk_used,
                    format_file_size(Some(used)),
                    format_file_size(Some(vol.total_bytes)),
                ),
                free_label: format!(
                    "{} {}",
                    s.disk_free,
                    format_file_size(Some(vol.free_bytes))
                ),
            }
        });
        items.push(FilesSidebarEntry {
            id: format!("vol-{}", vol.id),
            path: vol.path.to_string_lossy().into_owned(),
            label: vol.label.clone(),
            icon,
            section,
            badge,
            disk_usage,
        });
    }

    items
}

#[must_use]
pub fn map_shelf_item(item: &ShelfItem) -> FilesShelfItem {
    let icon = if item.is_dir {
        FilesEntryIconKind::Folder
    } else {
        let ext = item
            .path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        map_entry_icon_kind(shell_files::model::classify_extension(&ext), &ext)
    };
    FilesShelfItem {
        path: item.path.to_string_lossy().into_owned(),
        name: item.name.clone(),
        is_dir: item.is_dir,
        icon,
    }
}

#[must_use]
pub fn map_transfer_progress(p: &TransferProgress, locale: UiLocale) -> FilesTransferStatus {
    let s = files_strings(locale);
    let label = match p.kind {
        TransferKind::Copy => s.ctx_copy,
        TransferKind::Move => s.shelf_move_here,
        TransferKind::DeleteToTrash => s.ctx_move_to_trash,
        TransferKind::PermanentDelete => s.ctx_delete_permanently,
        TransferKind::ExtractArchive => s.archive_badge,
        TransferKind::CreateZip => s.ctx_compress_zip,
    };
    let progress = if p.finished {
        1.0
    } else if p.bytes_total > 0 {
        (p.bytes_done as f32 / p.bytes_total as f32).clamp(0.0, 1.0)
    } else if p.items_total > 0 {
        (p.items_done as f32 / p.items_total as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let failed_items: Vec<FilesTransferFailureItem> = p
        .failed_items
        .iter()
        .map(|f| FilesTransferFailureItem {
            path: f.path.to_string_lossy().into_owned(),
            name: f
                .path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| f.path.to_string_lossy().into_owned()),
            reason: f.reason.clone(),
            locking_processes: f
                .locking_processes
                .iter()
                .map(|proc_info| LockingProcessInfo {
                    name: proc_info.name.clone(),
                    pid: proc_info.pid,
                })
                .collect(),
            needs_elevation: f.needs_elevation,
        })
        .collect();
    FilesTransferStatus {
        task_id: p.task_id,
        label: label.to_owned(),
        current_item: p.current_item.clone(),
        items_done: p.items_done,
        items_total: p.items_total,
        progress,
        finished: p.finished || p.cancelled,
        error: p.error.clone(),
        bytes_per_sec: p.bytes_per_sec,
        eta_secs: p.eta_secs,
        paused: p.paused,
        verify_after_copy: p.verify_after_copy,
        failed_items,
    }
}

#[must_use]
pub fn map_preview_content(
    content: &PreviewContent,
    locale: UiLocale,
    image_pixels: Option<Pixels>,
) -> QuickLookPreviewKind {
    let s = files_strings(locale);
    match content {
        PreviewContent::Image { width, height, .. } => {
            QuickLookPreviewKind::Image(image_pixels, *width, *height)
        }
        PreviewContent::Text {
            text,
            truncated,
            language_hint,
            ..
        } => QuickLookPreviewKind::Text {
            content: text.clone(),
            language: language_hint.clone(),
            truncated: *truncated,
        },
        PreviewContent::Archive {
            entries,
            total_entries,
        } => QuickLookPreviewKind::Archive {
            items: entries
                .iter()
                .map(|e| {
                    let sz = if e.is_dir {
                        s.kind_folder.to_owned()
                    } else {
                        format_file_size(Some(e.size_bytes))
                    };
                    (e.path.clone(), sz)
                })
                .collect(),
            total: *total_entries,
        },
        PreviewContent::Directory {
            item_count,
            total_bytes,
        } => QuickLookPreviewKind::Directory {
            item_count: *item_count,
            total_size: format_file_size(Some(*total_bytes)),
        },
        PreviewContent::MediaMeta {
            extension,
            size_bytes,
            ..
        }
        | PreviewContent::Unsupported {
            extension,
            size_bytes,
        } => QuickLookPreviewKind::Meta {
            detail: format!(
                "{} · {}",
                ext_or(extension, s.kind_document),
                format_file_size(Some(*size_bytes))
            ),
        },
    }
}

#[must_use]
pub fn format_status_text(total: usize, selected: usize, locale: UiLocale) -> String {
    let s = files_strings(locale);
    if selected > 0 {
        format!("{total} {} · {selected} {}", s.items_unit, s.selected_unit)
    } else {
        format!("{total} {}", s.items_unit)
    }
}

#[must_use]
pub fn tab_title_for_location(location: &BrowseLocation, locale: UiLocale) -> String {
    let s = files_strings(locale);
    match location {
        BrowseLocation::Home => s.home_folder.to_owned(),
        BrowseLocation::Network => s.section_network.to_owned(),
        BrowseLocation::Local(p) => unc_server_name(p).unwrap_or_else(|| {
            p.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| p.to_string_lossy().into_owned())
        }),
        BrowseLocation::Archive(uri) => {
            if uri.inner_path.is_empty() {
                uri.archive_path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| s.archive_badge.to_owned())
            } else {
                uri.inner_path
                    .rsplit('/')
                    .next()
                    .unwrap_or(s.archive_badge)
                    .to_owned()
            }
        }
        BrowseLocation::Remote(uri) => {
            if uri.path == "/" {
                uri.host.clone()
            } else {
                uri.path
                    .rsplit('/')
                    .next()
                    .filter(|n| !n.is_empty())
                    .unwrap_or(&uri.host)
                    .to_owned()
            }
        }
        BrowseLocation::Portable(uri) => uri.device_name.clone(),
        BrowseLocation::TagFilter { tag_id } => format!("#{tag_id}"),
        BrowseLocation::SearchResults { query, .. } | BrowseLocation::GlobalSearch { query } => {
            format!("{}: {query}", s.search_placeholder)
        }
    }
}
