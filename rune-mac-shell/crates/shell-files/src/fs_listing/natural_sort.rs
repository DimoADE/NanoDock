//! Zero-allocation natural sort, wildcard/filter matching, and outline tree flattening.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::PathBuf;

use crate::model::{FileEntry, FilterSpec, SortColumn, SortOrder, SortSpec, extract_lowercase_ext};

/// Compares two strings using natural ordering (ASCII digit runs compared numerically,
/// ASCII letters compared case-insensitively with exact-case tie-break).
///
/// Designed for zero heap allocation on the hot path so 100k+ entries sort in milliseconds.
#[must_use]
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    let mut i = 0usize;
    let mut j = 0usize;
    let mut tie_break = Ordering::Equal;

    while i < ab.len() && j < bb.len() {
        let ca = ab[i];
        let cb = bb[j];

        if ca.is_ascii_digit() && cb.is_ascii_digit() {
            let a_start = i;
            while i < ab.len() && ab[i].is_ascii_digit() {
                i += 1;
            }
            let b_start = j;
            while j < bb.len() && bb[j].is_ascii_digit() {
                j += 1;
            }

            let ord = compare_digit_runs(&ab[a_start..i], &bb[b_start..j]);
            if ord != Ordering::Equal {
                return ord;
            }
            if tie_break == Ordering::Equal {
                tie_break = (i - a_start).cmp(&(j - b_start));
            }
            continue;
        }

        if ca.is_ascii() && cb.is_ascii() {
            let la = ca.to_ascii_lowercase();
            let lb = cb.to_ascii_lowercase();
            if la != lb {
                return la.cmp(&lb);
            }
            if tie_break == Ordering::Equal && ca != cb {
                tie_break = ca.cmp(&cb);
            }
            i += 1;
            j += 1;
            continue;
        }

        // Non-ASCII UTF-8 char fallback (still zero allocation).
        let Some(cha) = a[i..].chars().next() else {
            break;
        };
        let Some(chb) = b[j..].chars().next() else {
            break;
        };
        let ord = cmp_unicode_ci(cha, chb);
        if ord != Ordering::Equal {
            return ord;
        }
        if tie_break == Ordering::Equal && cha != chb {
            tie_break = cha.cmp(&chb);
        }
        i += cha.len_utf8();
        j += chb.len_utf8();
    }

    let len_ord = (ab.len() - i).cmp(&(bb.len() - j));
    if len_ord != Ordering::Equal {
        len_ord
    } else {
        tie_break
    }
}

fn compare_digit_runs(a: &[u8], b: &[u8]) -> Ordering {
    let a_nz = trim_leading_zeros(a);
    let b_nz = trim_leading_zeros(b);
    a_nz.len().cmp(&b_nz.len()).then_with(|| a_nz.cmp(b_nz))
}

#[inline]
fn trim_leading_zeros(digits: &[u8]) -> &[u8] {
    let first = digits.iter().position(|&b| b != b'0').unwrap_or(digits.len());
    &digits[first..]
}

#[inline]
fn cmp_unicode_ci(a: char, b: char) -> Ordering {
    let mut la = a.to_lowercase();
    let mut lb = b.to_lowercase();
    loop {
        match (la.next(), lb.next()) {
            (Some(ca), Some(cb)) => {
                if ca != cb {
                    return ca.cmp(&cb);
                }
            }
            (Some(_), None) => return Ordering::Greater,
            (None, Some(_)) => return Ordering::Less,
            (None, None) => return Ordering::Equal,
        }
    }
}

/// Sorts `entries` in-place according to `spec`.
pub fn sort_entries(entries: &mut [FileEntry], spec: SortSpec) {
    entries.sort_unstable_by(|a, b| {
        if spec.folders_first && a.is_dir != b.is_dir {
            return if a.is_dir {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }

        let primary = match spec.column {
            SortColumn::Name => natural_cmp(&a.name, &b.name),
            SortColumn::Modified => a
                .modified_unix_secs
                .cmp(&b.modified_unix_secs)
                .then_with(|| natural_cmp(&a.name, &b.name)),
            SortColumn::Size => a
                .size_bytes
                .unwrap_or(0)
                .cmp(&b.size_bytes.unwrap_or(0))
                .then_with(|| natural_cmp(&a.name, &b.name)),
            SortColumn::Kind => a
                .kind
                .sort_rank()
                .cmp(&b.kind.sort_rank())
                .then_with(|| a.extension.cmp(&b.extension))
                .then_with(|| natural_cmp(&a.name, &b.name)),
        };

        match spec.order {
            SortOrder::Asc => primary,
            SortOrder::Desc => primary.reverse(),
        }
    });
}

/// Pre-compiled filter avoiding per-entry lowercasing and wildcard vector allocations.
#[derive(Debug, Clone)]
pub struct CompiledFilter {
    show_hidden: bool,
    wanted_ext: Option<String>,
    min_size: Option<u64>,
    max_size: Option<u64>,
    query_lower: String,
    query_ascii: Option<Vec<u8>>,
    pattern_chars: Vec<char>,
    is_wildcard: bool,
}

impl CompiledFilter {
    /// Compiles a `FilterSpec` once before iterating over directory entries.
    #[must_use]
    pub fn new(filter: &FilterSpec) -> Self {
        let wanted_ext = filter
            .extension
            .as_deref()
            .map(|e| e.trim().trim_start_matches('.'))
            .filter(|e| !e.is_empty())
            .map(str::to_ascii_lowercase);
        let query = filter.query.trim();
        let is_wildcard = query.contains('*') || query.contains('?');
        let query_lower = if query.is_empty() {
            String::new()
        } else {
            query.to_lowercase()
        };
        let query_ascii = (!query_lower.is_empty() && query_lower.is_ascii())
            .then(|| query_lower.as_bytes().to_vec());
        let pattern_chars = if is_wildcard && query_ascii.is_none() {
            query_lower.chars().collect()
        } else {
            Vec::new()
        };
        Self {
            show_hidden: filter.show_hidden,
            wanted_ext,
            min_size: filter.min_size,
            max_size: filter.max_size,
            query_lower,
            query_ascii,
            pattern_chars,
            is_wildcard,
        }
    }

    /// Returns `true` if `show_hidden` is enabled.
    #[inline]
    #[must_use]
    pub const fn show_hidden(&self) -> bool {
        self.show_hidden
    }

    /// Fast pre-check on cheap Win32 attributes/size before decoding UTF-16 filenames.
    #[inline]
    #[must_use]
    pub fn matches_attrs_and_size(
        &self,
        is_dir: bool,
        size_bytes: Option<u64>,
        is_hidden: bool,
        is_system: bool,
    ) -> bool {
        if !self.show_hidden && (is_hidden || is_system) {
            return false;
        }
        if self.wanted_ext.is_some() && is_dir {
            return false;
        }
        if self.min_size.is_some() || self.max_size.is_some() {
            let Some(size) = size_bytes else {
                return false;
            };
            if let Some(min) = self.min_size
                && size < min
            {
                return false;
            }
            if let Some(max) = self.max_size
                && size > max
            {
                return false;
            }
        }
        true
    }

    /// Checks filename & extension constraints against a raw decoded `name` before building `FileEntry`.
    #[must_use]
    pub fn matches_name_and_ext(&self, name: &str, is_dir: bool) -> bool {
        if let Some(wanted) = self.wanted_ext.as_deref()
            && (is_dir || !name_matches_ext_lower(name, wanted))
        {
            return false;
        }
        self.matches_query(name)
    }

    /// Returns `true` if `entry` satisfies all constraints in this compiled filter.
    #[must_use]
    pub fn matches_entry(&self, entry: &FileEntry) -> bool {
        if !self.matches_attrs_and_size(
            entry.is_dir,
            entry.size_bytes,
            entry.is_hidden,
            entry.is_system,
        ) {
            return false;
        }
        if let Some(wanted) = self.wanted_ext.as_deref()
            && !entry.extension.eq_ignore_ascii_case(wanted)
        {
            return false;
        }
        self.matches_query(&entry.name)
    }

    fn matches_query(&self, name: &str) -> bool {
        if self.query_lower.is_empty() {
            return true;
        }
        if self.is_wildcard {
            if let Some(pat_ascii) = self.query_ascii.as_deref()
                && name.is_ascii()
            {
                return wildcard_match_ascii_icase(pat_ascii, name.as_bytes());
            }
            if !self.pattern_chars.is_empty() {
                return wildcard_match_chars(&self.pattern_chars, name);
            }
            let pat: Vec<char> = self.query_lower.chars().collect();
            return wildcard_match_chars(&pat, name);
        }
        if let Some(needle_ascii) = self.query_ascii.as_deref()
            && name.is_ascii()
        {
            let h = name.as_bytes();
            if needle_ascii.len() > h.len() {
                return false;
            }
            return h
                .windows(needle_ascii.len())
                .any(|win| win.eq_ignore_ascii_case(needle_ascii));
        }
        name.to_lowercase().contains(&self.query_lower)
    }
}

fn name_matches_ext_lower(name: &str, wanted_lower: &str) -> bool {
    if wanted_lower.contains('.') {
        return extract_lowercase_ext(name) == wanted_lower;
    }
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() => {
            if (ext.eq_ignore_ascii_case("gz")
                || ext.eq_ignore_ascii_case("bz2")
                || ext.eq_ignore_ascii_case("xz"))
                && stem.len() >= 4
                && stem.is_char_boundary(stem.len() - 4)
                && stem[stem.len() - 4..].eq_ignore_ascii_case(".tar")
            {
                return false;
            }
            ext.eq_ignore_ascii_case(wanted_lower)
        }
        _ => false,
    }
}

/// Returns `true` if `entry` satisfies all constraints in `filter`.
#[must_use]
pub fn matches_filter(entry: &FileEntry, filter: &FilterSpec) -> bool {
    CompiledFilter::new(filter).matches_entry(entry)
}

/// Filters `entries` according to `filter`, preserving their relative order.
#[must_use]
pub fn filter_entries(entries: &[FileEntry], filter: &FilterSpec) -> Vec<FileEntry> {
    let compiled = CompiledFilter::new(filter);
    entries
        .iter()
        .filter(|entry| compiled.matches_entry(entry))
        .cloned()
        .collect()
}

/// Case-insensitive wildcard matcher supporting `*` (0+ chars) and `?` (1 char).
#[must_use]
pub fn wildcard_match(pattern: &str, text: &str) -> bool {
    if pattern.is_ascii() && text.is_ascii() {
        let lower_pat: Vec<u8> = pattern.bytes().map(|b| b.to_ascii_lowercase()).collect();
        return wildcard_match_ascii_icase(&lower_pat, text.as_bytes());
    }
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    wildcard_match_chars(&p, text)
}

fn wildcard_match_ascii_icase(p: &[u8], t: &[u8]) -> bool {
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_idx: Option<usize> = None;
    let mut match_idx = 0usize;

    while ti < t.len() {
        if pi < p.len() && (p[pi] == b'?' || p[pi] == t[ti].to_ascii_lowercase()) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == b'*' {
            star_idx = Some(pi);
            match_idx = ti;
            pi += 1;
        } else if let Some(star) = star_idx {
            pi = star + 1;
            match_idx += 1;
            ti = match_idx;
        } else {
            return false;
        }
    }

    while pi < p.len() && p[pi] == b'*' {
        pi += 1;
    }
    pi == p.len()
}

fn wildcard_match_chars(p: &[char], text: &str) -> bool {
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_idx: Option<usize> = None;
    let mut match_idx = 0usize;

    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_idx = Some(pi);
            match_idx = ti;
            pi += 1;
        } else if let Some(star) = star_idx {
            pi = star + 1;
            match_idx += 1;
            ti = match_idx;
        } else {
            return false;
        }
    }

    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Flattens `root_entries` and any cached expanded subdirectories into an indented outline list.
#[must_use]
pub fn build_expanded_tree(
    root_entries: &[FileEntry],
    expanded_children: &HashMap<PathBuf, Vec<FileEntry>>,
    max_depth: u8,
) -> Vec<FileEntry> {
    let mut out = Vec::with_capacity(root_entries.len());
    append_level(root_entries, expanded_children, 0, max_depth, &mut out);
    out
}

fn append_level(
    entries: &[FileEntry],
    expanded_children: &HashMap<PathBuf, Vec<FileEntry>>,
    depth: u8,
    max_depth: u8,
    out: &mut Vec<FileEntry>,
) {
    for entry in entries {
        let mut item = entry.clone();
        item.depth = depth;
        let children = if item.is_dir && depth < max_depth {
            expanded_children.get(&item.path)
        } else {
            None
        };
        if let Some(child_list) = children {
            item.expanded = true;
            item.child_count = Some(child_list.len());
            item.has_children = !child_list.is_empty();
            out.push(item);
            append_level(child_list, expanded_children, depth + 1, max_depth, out);
        } else {
            item.expanded = false;
            out.push(item);
        }
    }
}
