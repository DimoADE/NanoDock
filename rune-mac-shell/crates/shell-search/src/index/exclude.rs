//! Compiled path/segment exclusion filter and ancestor propagation for `VolumeIndex`.

use super::volume_index::PARENT_ROOT;

/// Compiled path/segment exclusion filter applied during indexing and live USN updates.
#[derive(Debug, Clone, Default)]
pub struct ExcludeFilter {
    /// Exact lowercase directory/file names (e.g. `"$recycle.bin"`, `"system volume information"`).
    segment_names: Vec<String>,
    /// Lowercase path substrings containing `\` (e.g. `"windows\\winsxs"`).
    path_substrings: Vec<String>,
}

impl ExcludeFilter {
    /// Default Windows system noise exclusions keeping memory compact and results clean.
    pub fn default_patterns() -> Vec<String> {
        vec![
            "$Recycle.Bin".to_string(),
            "System Volume Information".to_string(),
            r"Windows\WinSxS".to_string(),
            r"Windows\servicing".to_string(),
            "$Extend".to_string(),
        ]
    }

    pub fn from_patterns(patterns: &[String]) -> Self {
        let mut segment_names = Vec::new();
        let mut path_substrings = Vec::new();
        for raw in patterns {
            let norm = raw.trim().replace('/', "\\").to_ascii_lowercase();
            let norm = norm.trim_matches('\\').to_string();
            if norm.is_empty() {
                continue;
            }
            if norm.contains('\\') {
                path_substrings.push(norm);
            } else {
                segment_names.push(norm);
            }
        }
        Self {
            segment_names,
            path_substrings,
        }
    }

    /// Fast single-name check (no path building required).
    #[inline]
    pub fn matches_segment_lower(&self, lower_name: &str) -> bool {
        // Always exclude internal NTFS root metadata files ($MFT, $LogFile, $Bitmap, etc.).
        if lower_name.starts_with('$')
            && matches!(
                lower_name,
                "$mft"
                    | "$mftmirr"
                    | "$logfile"
                    | "$volume"
                    | "$attrdef"
                    | "$bitmap"
                    | "$boot"
                    | "$badclus"
                    | "$secure"
                    | "$upcase"
                    | "$extend"
                    | "$usnjrnl"
                    | "$objid"
                    | "$quota"
                    | "$reparse"
                    | "$rmmetadata"
                    | "$recycle.bin"
            )
        {
            return true;
        }
        self.segment_names.iter().any(|s| s == lower_name)
    }

    /// Checks whether a lowercased full path matches any multi-segment exclusion pattern.
    #[inline]
    pub fn matches_path_lower(&self, lower_full_path: &str) -> bool {
        self.path_substrings
            .iter()
            .any(|sub| lower_full_path.contains(sub.as_str()))
    }

    #[inline]
    pub fn has_path_rules(&self) -> bool {
        !self.path_substrings.is_empty()
    }
}

pub(super) fn is_ancestor_excluded(start: usize, parent_ids: &[u32], state: &mut [u8]) -> bool {
    let mut chain = [0usize; 128];
    let mut depth = 0usize;
    let mut cur = start;
    let mut excluded = false;

    while depth < chain.len() {
        match state[cur] {
            1 => {
                excluded = false;
                break;
            }
            2 => {
                excluded = true;
                break;
            }
            _ => {}
        }
        chain[depth] = cur;
        depth += 1;
        let p = parent_ids[cur];
        if p == PARENT_ROOT || (p as usize) >= parent_ids.len() || (p as usize) == cur {
            break;
        }
        cur = p as usize;
    }

    let mark = if excluded { 2 } else { 1 };
    for &node in &chain[..depth] {
        state[node] = mark;
    }
    excluded
}
