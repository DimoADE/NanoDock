//! `NSIDX01` compressed binary index snapshot persistence and CRC32 integrity verification.

pub mod codec;
pub mod crc32;
pub mod mmap_store;
pub mod store;

#[cfg(test)]
mod tests;

pub use codec::{
    SNAPSHOT_HEADER_BYTES, SNAPSHOT_MAGIC, SNAPSHOT_SCHEMA_VERSION, decode_snapshot,
    encode_snapshot,
};
pub use crc32::crc32_ieee;
pub use mmap_store::{
    MMAP_COLUMN_ALIGN, MMAP_SNAPSHOT_MAGIC, MMAP_SNAPSHOT_VERSION, MappedSnapshotFile,
    MappedVolumeView, load_mapped_snapshot, open_mapped_snapshot, save_mapped_snapshot_atomic,
};
pub use store::{load_snapshot, save_snapshot_atomic};
