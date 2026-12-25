#![cfg_attr(not(test), warn(clippy::too_many_lines))]
//! Decoupled File Drop Shelf & Rich Clipboard History service crate for NanoIsland.

mod clipboard_listener;
pub mod clipboard_win;
pub mod service;
pub mod store;

#[cfg(test)]
mod tests;

pub use clipboard_win::{
    ClipboardBackend, ClipboardReadOutcome, SENSITIVE_CLIPBOARD_FORMATS, Win32ClipboardBackend,
    bmp_bytes_to_dib, build_hdrop_bytes, can_include_in_history_allows, clipboard_sequence_number,
    dib_to_bmp_bytes, image_bytes_to_dib, image_file_to_dib, is_sensitive_format_name,
    parse_hdrop_bytes, read_clipboard_text_safe, read_foreground_app_title,
    should_skip_clipboard_formats, should_skip_clipboard_metadata, write_clipboard_dib,
    write_clipboard_hdrop, write_clipboard_text,
};
pub use service::{NoopShelfBridge, ShelfEcosystemBridge, ShelfService};
pub use store::{
    DEFAULT_STORAGE_FILE_NAME, IMAGE_EXTENSIONS, MAX_PREVIEW_CHARS, MAX_UNPINNED_CLIPS,
    ShelfStore, build_files_preview, build_text_preview, bytes_sha256_hex, content_sha256_hex,
    current_unix_secs, default_clipboard_thumbs_dir, default_storage_path, is_image_extension,
    normalize_path_key,
};
