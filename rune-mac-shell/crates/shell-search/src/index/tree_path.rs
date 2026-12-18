//! Zero-syscall in-memory parent-chain path reconstruction and subtree ancestry helpers.

use std::path::Path;

use crate::index::volume_index::{PARENT_ROOT, VolumeIndex, node_attr};

const MAX_TREE_DEPTH: usize = 128;

/// Reconstructs the parent directory path (without trailing backslash unless volume root,
/// e.g. `"C:\\"` or `"C:\\Users\\demo"`) into `out`.
pub fn build_parent_path(vol: &VolumeIndex, local_id: u32, out: &mut String) {
    out.clear();
    let Some(&first_parent) = vol.parent_ids.get(local_id as usize) else {
        out.push_str(&vol.mount_point);
        return;
    };
    if first_parent == PARENT_ROOT {
        out.push_str(&vol.mount_point);
        return;
    }

    let mut stack = [0u32; MAX_TREE_DEPTH];
    let mut depth = 0usize;
    let mut cur = first_parent;

    while cur != PARENT_ROOT && depth < MAX_TREE_DEPTH {
        let idx = cur as usize;
        if idx >= vol.parent_ids.len() {
            break;
        }
        stack[depth] = cur;
        depth += 1;
        let next = vol.parent_ids[idx];
        if next == cur {
            break;
        }
        cur = next;
    }

    out.push_str(&vol.mount_point);
    for i in (0..depth).rev() {
        if i + 1 < depth {
            out.push('\\');
        }
        out.push_str(vol.name_of(stack[i]));
    }
}

/// Reconstructs the full path (e.g. `"C:\\Users\\demo\\report.pdf"`) into `out`.
pub fn build_full_path(vol: &VolumeIndex, local_id: u32, out: &mut String) {
    build_parent_path(vol, local_id, out);
    if !out.ends_with('\\') && !out.is_empty() {
        out.push('\\');
    }
    out.push_str(vol.name_of(local_id));
}

/// Reconstructs a lowercased full path into `out` (used for case-insensitive path matching).
pub fn build_lower_full_path(vol: &VolumeIndex, local_id: u32, out: &mut String) {
    out.clear();
    let mut stack = [0u32; MAX_TREE_DEPTH];
    let mut depth = 0usize;
    let mut cur = local_id;

    while cur != PARENT_ROOT && depth < MAX_TREE_DEPTH {
        let idx = cur as usize;
        if idx >= vol.parent_ids.len() {
            break;
        }
        stack[depth] = cur;
        depth += 1;
        let next = vol.parent_ids[idx];
        if next == cur {
            break;
        }
        cur = next;
    }

    for ch in vol.mount_point.chars() {
        for lc in ch.to_lowercase() {
            out.push(lc);
        }
    }
    for i in (0..depth).rev() {
        if i + 1 < depth {
            out.push('\\');
        }
        let start = out.len();
        out.push_str(vol.folded_or_raw(stack[i]));
        out[start..].make_ascii_lowercase();
    }
}

/// Computes the directory nesting depth relative to the volume root (direct children = 1).
#[inline]
pub fn node_depth(vol: &VolumeIndex, local_id: u32) -> usize {
    let mut depth = 1usize;
    let mut cur = match vol.parent_ids.get(local_id as usize) {
        Some(&p) => p,
        None => return 0,
    };
    while cur != PARENT_ROOT && depth < MAX_TREE_DEPTH {
        depth += 1;
        let next = match vol.parent_ids.get(cur as usize) {
            Some(&p) => p,
            None => break,
        };
        if next == cur {
            break;
        }
        cur = next;
    }
    depth
}

/// Checks if `local_id` is a strict descendant of `ancestor_local_id` (optionally within
/// `max_depth` relative hops, where direct children have relative depth 1).
#[inline]
pub fn is_under_ancestor(
    vol: &VolumeIndex,
    local_id: u32,
    ancestor_local_id: u32,
    max_depth: Option<usize>,
) -> bool {
    let limit = max_depth.unwrap_or(MAX_TREE_DEPTH).min(MAX_TREE_DEPTH);
    let mut cur = match vol.parent_ids.get(local_id as usize) {
        Some(&p) => p,
        None => return false,
    };
    let mut hops = 1usize;
    while cur != PARENT_ROOT && hops <= limit {
        if cur == ancestor_local_id {
            return true;
        }
        let next = match vol.parent_ids.get(cur as usize) {
            Some(&p) => p,
            None => return false,
        };
        if next == cur {
            return false;
        }
        cur = next;
        hops += 1;
    }
    false
}

/// Normalizes a Windows path string for case-insensitive comparison (`/` -> `\`, strips trailing `\`).
pub fn normalize_win_path_lower(path: &str) -> String {
    let mut s = path.trim().replace('/', "\\").to_lowercase();
    if let Some(stripped) = s.strip_prefix(r"\\?\") {
        s = stripped.to_string();
    }
    if s.len() > 3 {
        while s.ends_with('\\') {
            s.pop();
        }
    }
    s
}

/// Locates a directory/file node inside `vol` matching `target_path` (case-insensitive).
///
/// Returns `Some(PARENT_ROOT)` when `target_path` equals the volume's mount root itself.
pub fn find_node_by_path(vol: &VolumeIndex, target_path: &Path) -> Option<u32> {
    let target_str = target_path.to_string_lossy();
    let target_norm = normalize_win_path_lower(&target_str);
    let mount_norm = normalize_win_path_lower(&vol.mount_point);

    let mount_prefix = mount_norm.trim_end_matches('\\');
    if target_norm == mount_norm || target_norm == mount_prefix {
        return Some(PARENT_ROOT);
    }

    let rel = target_norm
        .strip_prefix(mount_prefix)?
        .strip_prefix('\\')?;
    if rel.is_empty() {
        return Some(PARENT_ROOT);
    }

    let segments: Vec<&str> = rel.split('\\').filter(|s| !s.is_empty()).collect();
    if segments.is_empty() {
        return Some(PARENT_ROOT);
    }

    let mut cur_parent = PARENT_ROOT;
    for &seg in &segments {
        let mut found = None;
        for idx in 0..vol.len() {
            if vol.parent_ids[idx] == cur_parent
                && (vol.attr_bits[idx] & node_attr::DELETED) == 0
                && vol.folded_or_raw(idx as u32).eq_ignore_ascii_case(seg)
            {
                found = Some(idx as u32);
                break;
            }
        }
        cur_parent = found?;
    }
    Some(cur_parent)
}
