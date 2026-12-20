//! Shared archive bridge delegating format detection, browsing, extraction, creation, and preview
//! to `shell-archive`.

mod bridge;
mod detect;

pub(crate) use bridge::open_archive_index_cached;
pub use bridge::{
    ArchiveIndex, Codepage, ExtractMode, ExtractSummary, clear_archive_index_cache,
    create_zip_from_paths, extract_archive, list_archive_dir, list_archive_dir_from_index,
    list_archive_dir_with_codepage, open_shared_archive_index, preview_archive_entries,
    smart_extract_archive,
};
pub use detect::{
    ArchiveFormat, RawArchiveEntry, aggregate_direct_children, detect_archive_format,
    is_supported_archive, resolve_safe_extract_path, sanitize_archive_rel_path,
};
