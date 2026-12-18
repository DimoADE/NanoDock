//! NTFS/ReFS MFT & USN Journal low-level bindings.
//!
//! Adapted from `wangfu91/usn-journal-rs` (MIT License) for workspace `windows` 0.62.

pub mod journal;
pub mod mft;
pub mod types;
pub mod volume;

#[cfg(test)]
mod tests;

pub use journal::usn_error;
pub use mft::{FsctlUsnScanner, VolumeScanner};
pub use types::{
    Fid, RawUsnRecordRef, Usn, UsnJournalInfo, VolumeDescriptor, VolumeFsKind, file_attr, reason,
};
pub use volume::{VolumeHandle, is_process_elevated, list_local_volumes};
