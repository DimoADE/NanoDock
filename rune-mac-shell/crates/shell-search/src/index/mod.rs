//! Compact Structure-of-Arrays (SoA) per-volume memory index, path tree, and USN delta engine.

pub mod arena;
mod compaction;
pub mod delta;
pub mod dir_sizes;
pub mod exclude;
pub mod ext_table;
pub(crate) mod fid_table;
mod meta_cache;
pub mod tree_path;
pub mod volume_index;

#[cfg(test)]
mod tests;

pub use arena::{GlobalNodeId, NameSpan, StringArena};
pub use delta::{CoalescedOp, UsnChangeRecord, UsnCoalescer, apply_usn_batch};
pub use dir_sizes::{IndexedChildDirSize, compute_child_dir_sizes};
pub use ext_table::{EXT_NONE, ExtTable, cat_mask, classify_ext_lower, extract_ext_from_name};
pub use tree_path::{
    build_full_path, build_lower_full_path, build_parent_path, find_node_by_path,
    is_under_ancestor, node_depth, normalize_win_path_lower,
};
pub use volume_index::{
    ExcludeFilter, LazyMeta, PARENT_ROOT, VolumeIndex, encode_attr_bits, node_attr,
};
