//! Shared archive bridge delegating format detection, browsing, extraction, creation, and preview
//! to `shell-archive`.

mod bridge;
mod detect;
mod pause_bridge;

pub(crate) use bridge::open_archive_index_cached;
pub use bridge::{
    ArchiveIndex, ArchiveListResult, ArchiveVolumeSet, Codepage, ExtractMode, ExtractSummary,
    add_paths_to_archive, cached_archive_password, clear_all_archive_passwords,
    clear_archive_index_cache, clear_archive_password, create_zip_from_paths,
    delete_archive_entries, detect_archive_volume_set, extract_archive,
    invalidate_archive_index_cache, is_archive_writable, is_password_required_error,
    list_archive_dir, list_archive_dir_checked, list_archive_dir_from_index,
    list_archive_dir_with_codepage, open_shared_archive_index, preview_archive_entries,
    propagate_motw_to_file, read_archive_entry_bytes, read_motw_zone_identifier,
    rename_archive_entry, set_archive_password, smart_extract_archive,
};
pub use detect::{
    ArchiveFormat, RawArchiveEntry, aggregate_direct_children, detect_archive_format,
    is_split_archive_first_volume, is_split_archive_member, is_supported_archive,
    parse_archive_penetration_path, resolve_safe_extract_path, sanitize_archive_rel_path,
};
pub use pause_bridge::{create_zip_from_paths_with_pause, extract_archive_with_pause};
