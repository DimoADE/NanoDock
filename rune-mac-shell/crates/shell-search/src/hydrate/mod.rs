//! Lazy Win32 file metadata hydration (`GetFileAttributesExW`) and invalidation.

pub mod worker;

#[cfg(test)]
mod tests;

pub use worker::{
    filetime_to_epoch_secs, hydrate_nodes, hydrate_volume_candidates, invalidate_node,
    query_file_meta,
};
