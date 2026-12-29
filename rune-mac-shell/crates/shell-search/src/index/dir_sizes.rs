//! Single-pass in-memory subtree folder size aggregation over `VolumeIndex` (`SR-P2-01`).

use std::path::PathBuf;

use crate::index::tree_path::build_full_path;
use crate::index::volume_index::{PARENT_ROOT, VolumeIndex, node_attr};

const MAX_PARENT_HOPS: usize = 128;
const BUCKET_UNVISITED: i32 = -2;
const BUCKET_OUTSIDE: i32 = -1;

/// Aggregated in-memory subtree metrics for a single direct child directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedChildDirSize {
    pub path: PathBuf,
    pub total_bytes: u64,
    pub file_count: usize,
    pub dir_count: usize,
}

struct DirBucket {
    node_id: u32,
    total_bytes: u64,
    file_count: usize,
    dir_count: usize,
}

/// Computes aggregated `(total_bytes, file_count, dir_count)` for every live direct child
/// directory of `parent_node_id` in a single amortized O(N) memoized parent-chain pass over
/// `vol` with zero disk I/O.
///
/// Pass `PARENT_ROOT` as `parent_node_id` to aggregate top-level directories under the volume
/// mount root. Returns results sorted by `total_bytes` descending, then `path` ascending.
pub fn compute_child_dir_sizes(vol: &VolumeIndex, parent_node_id: u32) -> Vec<IndexedChildDirSize> {
    let n = vol.len();
    if n == 0 {
        return Vec::new();
    }
    if parent_node_id != PARENT_ROOT {
        let p_idx = parent_node_id as usize;
        if p_idx >= n
            || (vol.attr_bits[p_idx] & node_attr::DELETED) != 0
            || (vol.attr_bits[p_idx] & node_attr::DIR) == 0
        {
            return Vec::new();
        }
    }

    let mut buckets: Vec<DirBucket> = Vec::new();
    let mut bucket_of = vec![BUCKET_UNVISITED; n];
    if parent_node_id != PARENT_ROOT {
        bucket_of[parent_node_id as usize] = BUCKET_OUTSIDE;
    }

    for idx in 0..n {
        let bits = vol.attr_bits[idx];
        if (bits & node_attr::DELETED) != 0 {
            bucket_of[idx] = BUCKET_OUTSIDE;
            continue;
        }
        if (bits & node_attr::DIR) != 0 && vol.parent_ids[idx] == parent_node_id {
            let bucket_idx = buckets.len() as i32;
            bucket_of[idx] = bucket_idx;
            buckets.push(DirBucket {
                node_id: idx as u32,
                total_bytes: 0,
                file_count: 0,
                dir_count: 0,
            });
        }
    }

    if buckets.is_empty() {
        return Vec::new();
    }

    let mut trail = Vec::with_capacity(32);
    for idx in 0..n {
        let bits = vol.attr_bits[idx];
        if (bits & node_attr::DELETED) != 0 {
            continue;
        }
        // Direct children of `parent_node_id` (both direct child directories and sibling files)
        // are not descendants of any direct child directory bucket.
        if vol.parent_ids[idx] == parent_node_id {
            continue;
        }

        let resolved = resolve_bucket_memoized(vol, idx, &mut bucket_of, &mut trail);
        if resolved < 0 {
            continue;
        }

        let bucket = &mut buckets[resolved as usize];
        if (bits & node_attr::DIR) != 0 {
            bucket.dir_count += 1;
        } else {
            bucket.file_count += 1;
            if let Some(bytes) = vol.size_bytes_of(idx as u32) {
                bucket.total_bytes = bucket.total_bytes.saturating_add(bytes);
            }
        }
    }

    let mut path_buf = String::with_capacity(256);
    let mut results: Vec<IndexedChildDirSize> = Vec::with_capacity(buckets.len());
    for bucket in buckets {
        build_full_path(vol, bucket.node_id, &mut path_buf);
        results.push(IndexedChildDirSize {
            path: PathBuf::from(&path_buf),
            total_bytes: bucket.total_bytes,
            file_count: bucket.file_count,
            dir_count: bucket.dir_count,
        });
    }

    results.sort_by(|a, b| {
        b.total_bytes
            .cmp(&a.total_bytes)
            .then_with(|| a.path.cmp(&b.path))
    });
    results
}

#[inline]
fn resolve_bucket_memoized(
    vol: &VolumeIndex,
    start_idx: usize,
    bucket_of: &mut [i32],
    trail: &mut Vec<usize>,
) -> i32 {
    if bucket_of[start_idx] != BUCKET_UNVISITED {
        return bucket_of[start_idx];
    }

    trail.clear();
    let n = vol.len();
    let mut cur = start_idx;
    let resolved = loop {
        if trail.len() >= MAX_PARENT_HOPS {
            break BUCKET_OUTSIDE;
        }
        trail.push(cur);
        let parent = vol.parent_ids[cur];
        if parent == PARENT_ROOT {
            break BUCKET_OUTSIDE;
        }
        let p_idx = parent as usize;
        if p_idx >= n || p_idx == cur {
            break BUCKET_OUTSIDE;
        }
        if (vol.attr_bits[p_idx] & node_attr::DELETED) != 0 {
            break BUCKET_OUTSIDE;
        }
        let known = bucket_of[p_idx];
        if known != BUCKET_UNVISITED {
            break known;
        }
        cur = p_idx;
    };

    for &visited in trail.iter() {
        bucket_of[visited] = resolved;
    }
    resolved
}
