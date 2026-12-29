//! Pure-Rust zero-external-CLI Git repository status engine (`.git/HEAD`, `.git/index` v2/v3/v4,
//! `.gitignore`, anti-UNC NTLM guard, and adaptive backoff throttling).
//!
//! Security guarantees:
//! - Never spawns `git.exe` or reads untrusted `.git/config` hooks/filters.
//! - Rejects UNC / network paths (`\\server\share`, `\\?\UNC\...`) and `.git` pointer files
//!   (`gitdir: ...`) targeting UNC paths so Windows never emits SMB/NTLM credentials.

use std::collections::HashMap;
use std::fs;
use std::io;
#[cfg(windows)]
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[cfg(windows)]
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

use crate::model::{FileEntry, SiteKind, VcsFileStatus, VcsKind, VcsRepoSummary, classify_local_path_site};
use crate::win_shell::is_online_only_path;

use super::gitignore::GitIgnoreMatcher;
use super::svn::query_svn_directory_status;

const MAX_INDEX_ENTRIES: usize = 2_000_000;
const INDEX_FIXED_HEADER_LEN: usize = 62;

/// Parsed entry from a binary `.git/index` file (versions 2, 3, or 4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitIndexEntry {
    pub path: String,
    pub mtime_secs: u32,
    pub mtime_nanos: u32,
    pub file_size: u32,
    pub stage: u8,
    pub oid: [u8; 20],
    pub assume_valid: bool,
    pub intent_to_add: bool,
}

/// Computed VCS status map and repository summary for a single browsed directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VcsDirectoryStatus {
    pub summary: VcsRepoSummary,
    pub statuses: HashMap<PathBuf, VcsFileStatus>,
}

/// Adaptive backoff throttler that widens refresh intervals when repository scans grow slow.
#[derive(Debug, Clone)]
pub struct VcsThrottle {
    min_interval: Duration,
    max_interval: Duration,
    backoff_factor: u32,
    records: HashMap<PathBuf, ThrottleRecord>,
}

#[derive(Debug, Clone, Copy)]
struct ThrottleRecord {
    last_scan: Instant,
    cooldown: Duration,
}

impl Default for VcsThrottle {
    fn default() -> Self {
        Self::new(Duration::from_millis(250), Duration::from_secs(30))
    }
}

impl VcsThrottle {
    /// Creates an adaptive throttler bounded by `[min_interval, max_interval]`.
    #[must_use]
    pub fn new(min_interval: Duration, max_interval: Duration) -> Self {
        Self {
            min_interval,
            max_interval: max_interval.max(min_interval),
            backoff_factor: 8,
            records: HashMap::new(),
        }
    }

    /// Returns `true` if `repo_root` is eligible to be rescanned at `now`.
    #[must_use]
    pub fn should_refresh(&self, repo_root: &Path, now: Instant) -> bool {
        let Some(rec) = self.records.get(repo_root) else {
            return true;
        };
        now.saturating_duration_since(rec.last_scan) >= rec.cooldown
    }

    /// Records a completed scan duration and computes the next adaptive cooldown interval.
    pub fn record_scan(&mut self, repo_root: &Path, elapsed: Duration, now: Instant) -> Duration {
        let scaled = elapsed.saturating_mul(self.backoff_factor);
        let cooldown = scaled.clamp(self.min_interval, self.max_interval);
        self.records.insert(
            repo_root.to_path_buf(),
            ThrottleRecord {
                last_scan: now,
                cooldown,
            },
        );
        cooldown
    }

    /// Returns the currently active cooldown for `repo_root`, or `min_interval` if never scanned.
    #[must_use]
    pub fn cooldown_for(&self, repo_root: &Path) -> Duration {
        self.records
            .get(repo_root)
            .map_or(self.min_interval, |r| r.cooldown)
    }

    /// Clears the throttle record for `repo_root` (e.g. after a `.git/index` watcher event).
    pub fn invalidate(&mut self, repo_root: &Path) {
        self.records.remove(repo_root);
    }
}

/// Returns `true` when `path` is a UNC, SMB network, WSL UNC, or Win32 device path that MUST be
/// rejected by VCS scanners to prevent automatic SMB/NTLM authentication leakage.
#[must_use]
pub fn is_unsafe_vcs_path(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    let trimmed = raw.trim();
    if trimmed.starts_with(r"\\") || trimmed.starts_with("//") {
        let is_extended_drive = trimmed.len() >= 6
            && trimmed.starts_with(r"\\?\")
            && trimmed
                .as_bytes()
                .get(4)
                .is_some_and(u8::is_ascii_alphabetic)
            && trimmed.as_bytes().get(5) == Some(&b':');
        if !is_extended_drive {
            return true;
        }
    }
    matches!(
        classify_local_path_site(path),
        SiteKind::Network | SiteKind::Wsl
    )
}

/// Finds the enclosing Git `(worktree_root, git_dir)` for `dir`, strictly refusing UNC paths and
/// `.git` gitdir pointer files that redirect to UNC paths.
#[must_use]
pub fn find_git_repo(dir: &Path) -> Option<(PathBuf, PathBuf)> {
    if is_unsafe_vcs_path(dir) {
        return None;
    }
    let mut cursor = dir.to_path_buf();
    loop {
        if is_unsafe_vcs_path(&cursor) {
            return None;
        }
        let dot_git = cursor.join(".git");
        if let Ok(meta) = fs::symlink_metadata(&dot_git) {
            if meta.is_dir() {
                return Some((cursor, dot_git));
            }
            if meta.is_file() {
                let resolved = resolve_gitdir_pointer(&cursor, &dot_git)?;
                return Some((cursor, resolved));
            }
        }
        let parent = cursor.parent()?;
        if parent == cursor {
            return None;
        }
        cursor = parent.to_path_buf();
    }
}

fn resolve_gitdir_pointer(worktree_root: &Path, dot_git_file: &Path) -> Option<PathBuf> {
    if is_online_only_path(dot_git_file) {
        return None;
    }
    let content = fs::read_to_string(dot_git_file).ok()?;
    let first_line = content.lines().next()?.trim();
    let target_raw = first_line
        .get(..7)
        .filter(|p| p.eq_ignore_ascii_case("gitdir:"))
        .map(|_| first_line[7..].trim())?;
    if target_raw.is_empty() {
        return None;
    }
    let target_path = PathBuf::from(target_raw);
    if is_unsafe_vcs_path(&target_path) {
        return None;
    }
    let resolved = if target_path.is_absolute() {
        target_path
    } else {
        worktree_root.join(target_path)
    };
    if is_unsafe_vcs_path(&resolved) {
        return None;
    }
    // Reject symlinks/junctions (`FILE_ATTRIBUTE_REPARSE_POINT`) so a local `.git` pointer
    // cannot bounce through a local symlink onto a remote UNC share (A3-L1).
    let meta = fs::symlink_metadata(&resolved).ok()?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return None;
    }
    #[cfg(windows)]
    if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0 {
        return None;
    }
    Some(resolved)
}

/// Parses `.git/HEAD` to extract the active branch name (or 7-character detached commit SHA).
#[must_use]
pub fn parse_git_head(git_dir: &Path) -> String {
    let head_path = git_dir.join("HEAD");
    if is_online_only_path(&head_path) {
        return "HEAD".to_owned();
    }
    let Ok(raw) = fs::read_to_string(&head_path) else {
        return "HEAD".to_owned();
    };
    let line = raw.trim();
    if let Some(rest) = line.strip_prefix("ref:") {
        let ref_name = rest.trim();
        if let Some(branch) = ref_name.strip_prefix("refs/heads/") {
            return branch.to_owned();
        }
        if let Some(tag) = ref_name.strip_prefix("refs/tags/") {
            return format!("tag:{tag}");
        }
        return ref_name.to_owned();
    }
    if line.len() >= 7 && line.bytes().all(|b| b.is_ascii_hexdigit()) {
        return line[..7].to_owned();
    }
    "HEAD".to_owned()
}

/// Decodes a Git big-endian offset-encoding varint used by `.git/index` v4 prefix compression.
pub fn decode_git_varint(bytes: &[u8]) -> Option<(usize, usize)> {
    let first = *bytes.first()?;
    let mut value = usize::from(first & 0x7f);
    let mut consumed = 1usize;
    let mut cur = first;
    while (cur & 0x80) != 0 {
        cur = *bytes.get(consumed)?;
        consumed += 1;
        value = value.checked_add(1)?.checked_shl(7)?;
        value |= usize::from(cur & 0x7f);
    }
    Some((value, consumed))
}

/// Parses a binary `.git/index` file (versions 2, 3, and 4 including v4 path prefix compression).
pub fn parse_git_index(bytes: &[u8]) -> io::Result<Vec<GitIndexEntry>> {
    if bytes.len() < 12 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "git index too short for header",
        ));
    }
    if &bytes[0..4] != b"DIRC" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid git index magic (expected DIRC)",
        ));
    }
    let version = read_be_u32(bytes, 4)?;
    if !matches!(version, 2..=4) {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("unsupported git index version {version}"),
        ));
    }
    let count = read_be_u32(bytes, 8)? as usize;
    if count > MAX_INDEX_ENTRIES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("git index entry count {count} exceeds safety cap"),
        ));
    }

    let mut entries = Vec::with_capacity(count.min(4096));
    let mut cursor = 12usize;
    let mut prev_path = String::new();

    for _ in 0..count {
        let (entry, next_cursor) = parse_single_index_entry(bytes, cursor, version, &prev_path)?;
        prev_path.clone_from(&entry.path);
        entries.push(entry);
        cursor = next_cursor;
    }

    Ok(entries)
}

fn parse_single_index_entry(
    bytes: &[u8],
    entry_start: usize,
    version: u32,
    prev_path: &str,
) -> io::Result<(GitIndexEntry, usize)> {
    if entry_start + INDEX_FIXED_HEADER_LEN > bytes.len() {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "truncated git index entry header",
        ));
    }
    let mtime_secs = read_be_u32(bytes, entry_start + 8)?;
    let mtime_nanos = read_be_u32(bytes, entry_start + 12)?;
    let file_size = read_be_u32(bytes, entry_start + 36)?;
    let mut oid = [0u8; 20];
    oid.copy_from_slice(&bytes[entry_start + 40..entry_start + 60]);
    let flags = read_be_u16(bytes, entry_start + 60)?;

    let assume_valid = (flags & 0x8000) != 0;
    let extended = (flags & 0x4000) != 0;
    let stage = ((flags >> 12) & 0x03) as u8;
    let name_len_hint = usize::from(flags & 0x0fff);

    let mut cursor = entry_start + INDEX_FIXED_HEADER_LEN;
    let mut intent_to_add = false;
    if version >= 3 && extended {
        let ext_flags = read_be_u16(bytes, cursor)?;
        intent_to_add = (ext_flags & 0x2000) != 0;
        cursor += 2;
    }

    let (path, next_cursor) = if version == 4 {
        let (strip_len, varint_bytes) = decode_git_varint(&bytes[cursor..]).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "invalid git index v4 varint")
        })?;
        cursor += varint_bytes;
        let nul_rel = bytes[cursor..]
            .iter()
            .position(|&b| b == 0)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "unterminated git index v4 path",
                )
            })?;
        let suffix = String::from_utf8_lossy(&bytes[cursor..cursor + nul_rel]);
        cursor += nul_rel + 1;
        let keep_len = prev_path.len().checked_sub(strip_len).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "git index v4 strip length exceeds previous path length",
            )
        })?;
        let prefix = prev_path.get(..keep_len).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "git index v4 prefix split off UTF-8 boundary",
            )
        })?;
        (format!("{prefix}{suffix}"), cursor)
    } else {
        let path_bytes = if name_len_hint < 0x0fff && cursor + name_len_hint < bytes.len() {
            let slice = &bytes[cursor..cursor + name_len_hint];
            cursor += name_len_hint + 1;
            slice
        } else {
            let nul_rel = bytes[cursor..]
                .iter()
                .position(|&b| b == 0)
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "unterminated git index path",
                    )
                })?;
            let slice = &bytes[cursor..cursor + nul_rel];
            cursor += nul_rel + 1;
            slice
        };
        let rem = (cursor - entry_start) % 8;
        if rem != 0 {
            cursor = cursor.saturating_add(8 - rem);
        }
        (String::from_utf8_lossy(path_bytes).into_owned(), cursor)
    };

    Ok((
        GitIndexEntry {
            path,
            mtime_secs,
            mtime_nanos,
            file_size,
            stage,
            oid,
            assume_valid,
            intent_to_add,
        },
        next_cursor,
    ))
}

/// Computes pure-Rust Git status for `entries` inside `dir`, returning `None` if `dir` is not
/// inside a safe local Git worktree.
#[must_use]
pub fn query_git_directory_status(dir: &Path, entries: &[FileEntry]) -> Option<VcsDirectoryStatus> {
    let (repo_root, git_dir) = find_git_repo(dir)?;
    let branch = parse_git_head(&git_dir);
    let index_path = git_dir.join("index");
    let index_bytes = (!is_online_only_path(&index_path))
        .then(|| fs::read(&index_path).ok())
        .flatten();
    let index_entries = index_bytes
        .as_deref()
        .and_then(|b| parse_git_index(b).ok())
        .unwrap_or_default();

    let mut by_rel: HashMap<&str, Vec<&GitIndexEntry>> = HashMap::with_capacity(index_entries.len());
    for entry in &index_entries {
        by_rel.entry(entry.path.as_str()).or_default().push(entry);
    }

    let ignore_matcher = GitIgnoreMatcher::load_for_repo_dir(&repo_root, &git_dir, dir);
    let mut statuses = HashMap::with_capacity(entries.len());
    let mut dirty_count = 0usize;

    for file in entries {
        if file.name == ".git" {
            continue;
        }
        let Ok(rel_os) = file.path.strip_prefix(&repo_root) else {
            continue;
        };
        let rel = rel_os.to_string_lossy().replace('\\', "/");
        if rel.is_empty() {
            continue;
        }

        let status = if file.is_dir {
            classify_dir_entry(&repo_root, &rel, &index_entries, &ignore_matcher)
        } else {
            classify_file_entry(file, &rel, &by_rel, &ignore_matcher)
        };
        if matches!(
            status,
            VcsFileStatus::Modified
                | VcsFileStatus::Added
                | VcsFileStatus::Untracked
                | VcsFileStatus::Deleted
                | VcsFileStatus::Conflict
        ) {
            dirty_count += 1;
        }
        statuses.insert(file.path.clone(), status);
    }

    Some(VcsDirectoryStatus {
        summary: VcsRepoSummary {
            kind: VcsKind::Git,
            root: repo_root,
            branch,
            dirty_count,
        },
        statuses,
    })
}

/// Queries Git status first and falls back to SVN status when `dir` is inside a safe local repo.
#[must_use]
pub fn query_directory_vcs_status(dir: &Path, entries: &[FileEntry]) -> Option<VcsDirectoryStatus> {
    if is_unsafe_vcs_path(dir) {
        return None;
    }
    query_git_directory_status(dir, entries).or_else(|| query_svn_directory_status(dir, entries))
}

fn classify_file_entry(
    file: &FileEntry,
    rel: &str,
    by_rel: &HashMap<&str, Vec<&GitIndexEntry>>,
    ignore: &GitIgnoreMatcher,
) -> VcsFileStatus {
    let Some(records) = by_rel.get(rel) else {
        return if ignore.is_ignored(rel, false) {
            VcsFileStatus::Ignored
        } else {
            VcsFileStatus::Untracked
        };
    };
    if records.iter().any(|r| r.stage > 0) {
        return VcsFileStatus::Conflict;
    }
    let Some(rec) = records.first() else {
        return VcsFileStatus::Untracked;
    };
    if rec.intent_to_add {
        return VcsFileStatus::Added;
    }
    if rec.assume_valid {
        return VcsFileStatus::Clean;
    }
    let size_matches = file
        .size_bytes
        .is_some_and(|sz| (sz as u32) == rec.file_size);
    let mtime_matches =
        file.modified_unix_secs >= 0 && (file.modified_unix_secs as u32) == rec.mtime_secs;
    if size_matches && mtime_matches {
        VcsFileStatus::Clean
    } else {
        VcsFileStatus::Modified
    }
}

fn classify_dir_entry(
    repo_root: &Path,
    rel: &str,
    index_entries: &[GitIndexEntry],
    ignore: &GitIgnoreMatcher,
) -> VcsFileStatus {
    let prefix = format!("{rel}/");
    let mut best = VcsFileStatus::None;
    let mut saw_tracked = false;

    for entry in index_entries {
        if !entry.path.starts_with(&prefix) {
            continue;
        }
        saw_tracked = true;
        if entry.stage > 0 {
            return VcsFileStatus::Conflict;
        }
        if entry.intent_to_add {
            best = max_vcs_status(best, VcsFileStatus::Added);
            continue;
        }
        if entry.assume_valid {
            best = max_vcs_status(best, VcsFileStatus::Clean);
            continue;
        }
        let disk_path = repo_root.join(entry.path.replace('/', "\\"));
        match fs::metadata(&disk_path) {
            Ok(meta) => {
                let sz_ok = (meta.len() as u32) == entry.file_size;
                let mtime_ok = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .is_some_and(|d| (d.as_secs() as u32) == entry.mtime_secs);
                if sz_ok && mtime_ok {
                    best = max_vcs_status(best, VcsFileStatus::Clean);
                } else {
                    best = max_vcs_status(best, VcsFileStatus::Modified);
                }
            }
            Err(_) => {
                best = max_vcs_status(best, VcsFileStatus::Deleted);
            }
        }
    }

    if saw_tracked {
        return best;
    }
    if ignore.is_ignored(rel, true) {
        VcsFileStatus::Ignored
    } else {
        VcsFileStatus::Untracked
    }
}

fn max_vcs_status(a: VcsFileStatus, b: VcsFileStatus) -> VcsFileStatus {
    if status_priority(b) > status_priority(a) {
        b
    } else {
        a
    }
}

const fn status_priority(status: VcsFileStatus) -> u8 {
    match status {
        VcsFileStatus::None => 0,
        VcsFileStatus::Ignored => 1,
        VcsFileStatus::Clean => 2,
        VcsFileStatus::Untracked => 3,
        VcsFileStatus::Added => 4,
        VcsFileStatus::Deleted => 5,
        VcsFileStatus::Modified => 6,
        VcsFileStatus::Conflict => 7,
    }
}

fn read_be_u32(bytes: &[u8], offset: usize) -> io::Result<u32> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "unexpected EOF reading u32"))?;
    Ok(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_be_u16(bytes: &[u8], offset: usize) -> io::Result<u16> {
    let slice = bytes
        .get(offset..offset + 2)
        .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "unexpected EOF reading u16"))?;
    Ok(u16::from_be_bytes([slice[0], slice[1]]))
}
