//! `NSIDX01` compressed binary index snapshot persistence and CRC32 integrity verification.

pub mod codec;
pub mod crc32;
pub mod store;

#[cfg(test)]
mod tests;

pub use codec::{
    SNAPSHOT_HEADER_BYTES, SNAPSHOT_MAGIC, SNAPSHOT_SCHEMA_VERSION, decode_snapshot,
    encode_snapshot,
};
pub use crc32::crc32_ieee;
pub use store::{load_snapshot, save_snapshot_atomic};
