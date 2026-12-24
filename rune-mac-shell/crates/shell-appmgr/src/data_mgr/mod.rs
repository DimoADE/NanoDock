//! Application storage breakdown, safe cache cleanup, and atomic NTFS Directory Junction migration.

pub mod cache;
pub mod junction;
mod reparse;
pub mod storage;
mod tree_ops;
pub mod volumes;

#[cfg(test)]
mod storage_tests;
#[cfg(test)]
mod tests;

pub use cache::{clean_app_cache, is_safe_cache_dir};
pub use junction::{
    create_directory_junction, migrate_directory_atomic, read_directory_junction,
    remove_directory_junction, revert_migrated_directory,
};
pub use storage::{analyze_app_storage, is_directory_junction_or_reparse, measure_dir_size_safe};
pub use volumes::list_ntfs_migration_volumes;
