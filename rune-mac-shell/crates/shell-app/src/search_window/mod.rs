//! Standalone NanoSearch Liquid Glass host window, engine lifecycle, and NanoFiles adapter.

mod actions;
mod adapter;
mod host;
mod query;
mod scenes;

pub use adapter::NanoFilesSearchAdapter;
pub use host::window_spec;
pub(crate) use host::start_indexing;
