//! NanoSearch instant local file search engine (`shell-search`).
//!
//! Incorporates adapted NTFS/ReFS USN Journal & MFT enumeration abstractions
//! derived from `wangfu91/usn-journal-rs` (MIT License; see `THIRD_PARTY_NOTICES.md`).

#![cfg_attr(not(test), warn(clippy::too_many_lines))]

pub mod usn;
pub mod ipc;

#[cfg(feature = "engine")]
pub mod fallback;
#[cfg(feature = "engine")]
pub mod hydrate;
#[cfg(feature = "engine")]
pub mod index;
#[cfg(feature = "engine")]
pub mod query;
#[cfg(feature = "engine")]
pub mod service;
#[cfg(feature = "engine")]
pub mod snapshot;
