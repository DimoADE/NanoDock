//! Shared pure-Rust archive engine for NanoArchive, NanoFiles, and Windows shell integration.

#![cfg_attr(not(test), warn(clippy::too_many_lines))]

pub mod codecs;
pub mod crypto;
pub mod detect;
pub mod encoding;
pub mod model;
pub mod ops;
pub mod security;
pub mod smart_extract;
pub mod volumes;
pub mod win_assoc;

pub use model::*;
