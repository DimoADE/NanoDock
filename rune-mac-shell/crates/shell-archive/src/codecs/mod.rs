//! Pure-Rust archive codec backends and external probe interface.

pub mod dispatch;
pub mod external_probe;
pub mod rar_codec;
pub mod sevenz_codec;
pub mod tar_codec;
pub mod zip_codec;

pub use dispatch::{
    convert_archive, create_archive, edit_archive_in_place, extract_archive, open_archive,
    open_archive_with_external, probe_external_7z, read_entry_bytes, test_archive,
};
pub use external_probe::detect_installed_archive_tools;
