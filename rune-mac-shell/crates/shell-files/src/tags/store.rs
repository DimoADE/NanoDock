//! Cross-directory file color tag store backed by an append-only JSONL journal, dual $O(1)$
//! in-memory indices (`path -> tags` & `tag_id -> paths`), optional NTFS ADS dual-write, and
//! path-move tracking.

use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use crate::fs_listing::{CompiledFilter, sort_entries};
use crate::model::{
    BrowseLocation, DirSnapshot, FileEntry, FileTagDef, FilterSpec, SortSpec, TagColor,
};

use super::ads::write_tags_ads_preserving_mtime;

/// Returns the macOS Finder-aligned 7 default color tag definitions.
#[must_use]
pub fn default_tag_defs() -> Vec<FileTagDef> {
    vec![
        FileTagDef {
            id: "red".to_owned(),
            name: "Red".to_owned(),
            color: TagColor::Red,
        },
        FileTagDef {
            id: "orange".to_owned(),
            name: "Orange".to_owned(),
            color: TagColor::Orange,
        },
        FileTagDef {
            id: "yellow".to_owned(),
            name: "Yellow".to_owned(),
            color: TagColor::Yellow,
        },
        FileTagDef {
            id: "green".to_owned(),
            name: "Green".to_owned(),
            color: TagColor::Green,
        },
        FileTagDef {
            id: "blue".to_owned(),
            name: "Blue".to_owned(),
            color: TagColor::Blue,
        },
        FileTagDef {
            id: "purple".to_owned(),
            name: "Purple".to_owned(),
            color: TagColor::Purple,
        },
        FileTagDef {
            id: "gray".to_owned(),
            name: "Gray".to_owned(),
            color: TagColor::Gray,
        },
    ]
}

/// Single operation record appended as one JSON line in the tag journal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum TagJournalOp {
    DefineTag {
        def: FileTagDef,
    },
    DeleteTag {
        tag_id: String,
    },
    SetTags {
        path: String,
        tags: Vec<String>,
    },
    AddTag {
        path: String,
        tag_id: String,
    },
    RemoveTag {
        path: String,
        tag_id: String,
    },
    MovePath {
        from: String,
        to: String,
    },
}

/// Persistent cross-directory file color tag store with $O(1)$ bidirectional lookup.
#[derive(Debug, Clone)]
pub struct TagStore {
    journal_path: Option<PathBuf>,
    tag_defs: Vec<FileTagDef>,
    path_to_tags: HashMap<String, Vec<String>>,
    canonical_paths: HashMap<String, PathBuf>,
    tag_to_paths: HashMap<String, HashSet<String>>,
    cloud_roots: Vec<PathBuf>,
    ads_enabled: bool,
    journal_lines: usize,
}

impl Default for TagStore {
    fn default() -> Self {
        Self::in_memory()
    }
}

impl TagStore {
    /// Creates an in-memory-only tag store preloaded with the 7 default Finder color tags.
    #[must_use]
    pub fn in_memory() -> Self {
        Self {
            journal_path: None,
            tag_defs: default_tag_defs(),
            path_to_tags: HashMap::new(),
            canonical_paths: HashMap::new(),
            tag_to_paths: HashMap::new(),
            cloud_roots: Vec::new(),
            ads_enabled: true,
            journal_lines: 0,
        }
    }

    /// Opens or initializes a JSONL-backed [`TagStore`] at `journal_path` and replays all valid
    /// journal entries into the in-memory $O(1)$ indices.
    pub fn open(journal_path: PathBuf) -> io::Result<Self> {
        let mut store = Self::in_memory();
        store.journal_path = Some(journal_path.clone());
        if !journal_path.exists() {
            return Ok(store);
        }
        let file = fs::File::open(&journal_path)?;
        let reader = BufReader::new(file);
        for line_res in reader.lines() {
            let line = line_res?;
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(op) = serde_json::from_str::<TagJournalOp>(trimmed) {
                store.apply_op_in_memory(op);
                store.journal_lines += 1;
            }
        }
        Ok(store)
    }

    /// Enables or disables NTFS ADS dual-writing on tag mutations.
    pub fn set_ads_enabled(&mut self, enabled: bool) {
        self.ads_enabled = enabled;
    }

    /// Registers known cloud sync root folders that must never receive ADS writes.
    pub fn set_cloud_roots(&mut self, roots: Vec<PathBuf>) {
        self.cloud_roots = roots;
    }

    /// Returns all defined color tags.
    #[must_use]
    pub fn tag_defs(&self) -> &[FileTagDef] {
        &self.tag_defs
    }

    /// Returns the number of replayed/appended lines currently in the JSONL journal.
    #[must_use]
    pub const fn journal_line_count(&self) -> usize {
        self.journal_lines
    }

    /// $O(1)$ lookup of all tag IDs attached to `path`.
    #[must_use]
    pub fn tags_for_path(&self, path: &Path) -> Vec<String> {
        let key = normalize_path_key(path);
        self.path_to_tags.get(&key).cloned().unwrap_or_default()
    }

    /// $O(1)$ lookup of all file paths carrying `tag_id`.
    #[must_use]
    pub fn paths_for_tag(&self, tag_id: &str) -> Vec<PathBuf> {
        let Some(keys) = self.tag_to_paths.get(tag_id) else {
            return Vec::new();
        };
        let mut paths: Vec<PathBuf> = keys
            .iter()
            .filter_map(|k| self.canonical_paths.get(k).cloned())
            .collect();
        paths.sort();
        paths
    }

    /// Returns the count of tagged items per `tag_id`.
    #[must_use]
    pub fn tag_counts(&self) -> HashMap<String, usize> {
        self.tag_defs
            .iter()
            .map(|def| {
                let count = self.tag_to_paths.get(&def.id).map_or(0, HashSet::len);
                (def.id.clone(), count)
            })
            .collect()
    }

    /// Adds or updates a tag definition and appends it to the JSONL journal.
    pub fn upsert_tag_def(&mut self, def: FileTagDef) -> io::Result<()> {
        let op = TagJournalOp::DefineTag { def };
        self.append_journal_op(&op)?;
        self.apply_op_in_memory(op);
        Ok(())
    }

    /// Removes a tag definition and strips it from all indexed paths.
    pub fn delete_tag_def(&mut self, tag_id: &str) -> io::Result<()> {
        let affected = self.paths_for_tag(tag_id);
        let op = TagJournalOp::DeleteTag {
            tag_id: tag_id.to_owned(),
        };
        self.append_journal_op(&op)?;
        self.apply_op_in_memory(op);
        for path in affected {
            self.sync_ads_best_effort(&path);
        }
        Ok(())
    }

    /// Attaches `tag_id` to `path` (idempotent), appending to JSONL and syncing NTFS ADS.
    pub fn add_tag(&mut self, path: &Path, tag_id: &str) -> io::Result<()> {
        let op = TagJournalOp::AddTag {
            path: path.to_string_lossy().into_owned(),
            tag_id: tag_id.to_owned(),
        };
        self.append_journal_op(&op)?;
        self.apply_op_in_memory(op);
        self.sync_ads_best_effort(path);
        Ok(())
    }

    /// Detaches `tag_id` from `path`, appending to JSONL and syncing NTFS ADS.
    pub fn remove_tag(&mut self, path: &Path, tag_id: &str) -> io::Result<()> {
        let op = TagJournalOp::RemoveTag {
            path: path.to_string_lossy().into_owned(),
            tag_id: tag_id.to_owned(),
        };
        self.append_journal_op(&op)?;
        self.apply_op_in_memory(op);
        self.sync_ads_best_effort(path);
        Ok(())
    }

    /// Replaces the complete tag list on `path`, appending to JSONL and syncing NTFS ADS.
    pub fn set_tags(&mut self, path: &Path, tag_ids: Vec<String>) -> io::Result<()> {
        let deduped = dedup_tag_ids(tag_ids);
        let op = TagJournalOp::SetTags {
            path: path.to_string_lossy().into_owned(),
            tags: deduped,
        };
        self.append_journal_op(&op)?;
        self.apply_op_in_memory(op);
        self.sync_ads_best_effort(path);
        Ok(())
    }

    /// Attaches `tag_id` to every path in `paths`.
    pub fn batch_add_tag(&mut self, paths: &[PathBuf], tag_id: &str) -> io::Result<()> {
        for path in paths {
            self.add_tag(path, tag_id)?;
        }
        Ok(())
    }

    /// Removes `tag_id` from every path in `paths`.
    pub fn batch_remove_tag(&mut self, paths: &[PathBuf], tag_id: &str) -> io::Result<()> {
        for path in paths {
            self.remove_tag(path, tag_id)?;
        }
        Ok(())
    }

    /// Updates tags when a file or directory is renamed or moved from `from` to `to`, keeping
    /// both exact-path and descendant-path tags intact. Returns the number of migrated entries.
    pub fn notify_path_moved(&mut self, from: &Path, to: &Path) -> io::Result<usize> {
        let affected = self.collect_move_targets(from);
        if affected.is_empty() {
            return Ok(0);
        }
        let op = TagJournalOp::MovePath {
            from: from.to_string_lossy().into_owned(),
            to: to.to_string_lossy().into_owned(),
        };
        self.append_journal_op(&op)?;
        let moved_count = self.apply_move_in_memory(from, to);
        Ok(moved_count)
    }

    /// Rewrites the JSONL journal atomically to discard tombstones and superseded edits.
    pub fn compact(&mut self) -> io::Result<()> {
        let Some(journal_path) = self.journal_path.clone() else {
            return Ok(());
        };
        if let Some(parent) = journal_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let tmp_path = journal_path.with_extension("jsonl.tmp");
        let mut lines = 0usize;
        {
            let mut file = fs::File::create(&tmp_path)?;
            for def in &self.tag_defs {
                let op = TagJournalOp::DefineTag { def: def.clone() };
                write_jsonl_line(&mut file, &op)?;
                lines += 1;
            }
            let mut sorted_keys: Vec<&String> = self.path_to_tags.keys().collect();
            sorted_keys.sort();
            for key in sorted_keys {
                if let (Some(path), Some(tags)) =
                    (self.canonical_paths.get(key), self.path_to_tags.get(key))
                    && !tags.is_empty()
                {
                    let op = TagJournalOp::SetTags {
                        path: path.to_string_lossy().into_owned(),
                        tags: tags.clone(),
                    };
                    write_jsonl_line(&mut file, &op)?;
                    lines += 1;
                }
            }
            file.flush()?;
        }
        if fs::rename(&tmp_path, &journal_path).is_err() {
            if journal_path.exists() {
                fs::remove_file(&journal_path)?;
            }
            fs::rename(&tmp_path, &journal_path)?;
        }
        self.journal_lines = lines;
        Ok(())
    }

    /// Decorates a slice of [`FileEntry`] rows in place with their current tags in $O(N)$ time.
    pub fn apply_tags_to_entries(&self, entries: &mut [FileEntry]) {
        for entry in entries {
            let key = normalize_path_key(&entry.path);
            if let Some(tags) = self.path_to_tags.get(&key) {
                entry.tags.clone_from(tags);
            }
        }
    }

    /// Builds an aggregated virtual [`DirSnapshot`] of all existing files/folders carrying `tag_id`.
    #[must_use]
    pub fn build_tag_snapshot(
        &self,
        tag_id: &str,
        sort: SortSpec,
        filter: &FilterSpec,
        generation: u64,
    ) -> DirSnapshot {
        let compiled = CompiledFilter::new(filter);
        let mut entries = Vec::new();
        for path in self.paths_for_tag(tag_id) {
            let Ok(meta) = fs::metadata(&path) else {
                continue;
            };
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.to_string_lossy().into_owned());
            let is_dir = meta.is_dir();
            let size_bytes = if is_dir { None } else { Some(meta.len()) };
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs() as i64);
            let created = meta
                .created()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(modified, |d| d.as_secs() as i64);
            let mut entry = FileEntry::new(
                path.clone(),
                name,
                is_dir,
                meta.file_type().is_symlink(),
                size_bytes,
                modified,
                created,
                false,
                false,
                meta.permissions().readonly(),
            );
            entry.tags = self.tags_for_path(&path);
            if compiled.matches_entry(&entry) {
                entries.push(entry);
            }
        }
        sort_entries(&mut entries, sort);
        let total_size_bytes = entries.iter().filter_map(|e| e.size_bytes).sum();
        let total_count = entries.len();
        DirSnapshot {
            generation,
            location: BrowseLocation::TagFilter {
                tag_id: tag_id.to_owned(),
            },
            entries,
            total_count,
            total_size_bytes,
            is_network_path: false,
            truncated: false,
            is_partial: false,
            is_similar_fallback: false,
        }
    }

    fn append_journal_op(&mut self, op: &TagJournalOp) -> io::Result<()> {
        let Some(path) = &self.journal_path else {
            return Ok(());
        };
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let mut file = OpenOptions::new().create(true).append(true).open(path)?;
        write_jsonl_line(&mut file, op)?;
        file.flush()?;
        self.journal_lines += 1;
        Ok(())
    }

    fn apply_op_in_memory(&mut self, op: TagJournalOp) {
        match op {
            TagJournalOp::DefineTag { def } => {
                if let Some(existing) = self.tag_defs.iter_mut().find(|d| d.id == def.id) {
                    *existing = def;
                } else {
                    self.tag_defs.push(def);
                }
            }
            TagJournalOp::DeleteTag { tag_id } => {
                self.tag_defs.retain(|d| d.id != tag_id);
                if let Some(keys) = self.tag_to_paths.remove(&tag_id) {
                    for key in keys {
                        if let Some(tags) = self.path_to_tags.get_mut(&key) {
                            tags.retain(|t| t != &tag_id);
                            if tags.is_empty() {
                                self.path_to_tags.remove(&key);
                                self.canonical_paths.remove(&key);
                            }
                        }
                    }
                }
            }
            TagJournalOp::SetTags { path, tags } => {
                self.set_tags_in_memory(Path::new(&path), dedup_tag_ids(tags));
            }
            TagJournalOp::AddTag { path, tag_id } => {
                let p = Path::new(&path);
                let mut current = self.tags_for_path(p);
                if !current.iter().any(|t| t == &tag_id) {
                    current.push(tag_id);
                    self.set_tags_in_memory(p, current);
                }
            }
            TagJournalOp::RemoveTag { path, tag_id } => {
                let p = Path::new(&path);
                let mut current = self.tags_for_path(p);
                let before = current.len();
                current.retain(|t| t != &tag_id);
                if current.len() != before {
                    self.set_tags_in_memory(p, current);
                }
            }
            TagJournalOp::MovePath { from, to } => {
                let _ = self.apply_move_in_memory(Path::new(&from), Path::new(&to));
            }
        }
    }

    fn set_tags_in_memory(&mut self, path: &Path, tags: Vec<String>) {
        let key = normalize_path_key(path);
        if let Some(old_tags) = self.path_to_tags.remove(&key) {
            for old in old_tags {
                if let Some(set) = self.tag_to_paths.get_mut(&old) {
                    set.remove(&key);
                    if set.is_empty() {
                        self.tag_to_paths.remove(&old);
                    }
                }
            }
        }
        if tags.is_empty() {
            self.canonical_paths.remove(&key);
            return;
        }
        for tag in &tags {
            self.tag_to_paths
                .entry(tag.clone())
                .or_default()
                .insert(key.clone());
        }
        self.canonical_paths.insert(key.clone(), path.to_path_buf());
        self.path_to_tags.insert(key, tags);
    }

    fn collect_move_targets(&self, from: &Path) -> Vec<(String, PathBuf, Vec<String>)> {
        let from_key = normalize_path_key(from);
        let prefix = format!("{from_key}\\");
        let mut matches = Vec::new();
        for (key, tags) in &self.path_to_tags {
            if key == &from_key || key.starts_with(&prefix) {
                let orig = self
                    .canonical_paths
                    .get(key)
                    .cloned()
                    .unwrap_or_else(|| PathBuf::from(key));
                matches.push((key.clone(), orig, tags.clone()));
            }
        }
        matches
    }

    fn apply_move_in_memory(&mut self, from: &Path, to: &Path) -> usize {
        let from_key = normalize_path_key(from);
        let targets = self.collect_move_targets(from);
        let moved = targets.len();
        for (old_key, old_path, tags) in targets {
            self.set_tags_in_memory(&old_path, Vec::new());
            let new_path = if old_key == from_key {
                to.to_path_buf()
            } else if let Ok(rel) = old_path.strip_prefix(from) {
                to.join(rel)
            } else {
                let suffix = old_key
                    .strip_prefix(&from_key)
                    .unwrap_or("")
                    .trim_start_matches('\\');
                to.join(suffix)
            };
            self.set_tags_in_memory(&new_path, tags);
        }
        moved
    }

    fn is_under_cloud_root(&self, path: &Path) -> bool {
        let norm = normalize_path_key(path);
        self.cloud_roots.iter().any(|root| {
            let r = normalize_path_key(root);
            norm == r || norm.strip_prefix(&r).is_some_and(|rest| rest.starts_with('\\'))
        })
    }

    fn sync_ads_best_effort(&self, path: &Path) {
        if !self.ads_enabled || !path.exists() {
            return;
        }
        let tags = self.tags_for_path(path);
        let is_cloud = self.is_under_cloud_root(path);
        let _ = write_tags_ads_preserving_mtime(path, &tags, is_cloud);
    }
}

fn write_jsonl_line(writer: &mut impl Write, op: &TagJournalOp) -> io::Result<()> {
    let encoded = serde_json::to_string(op).map_err(|err| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("failed to serialize tag journal op: {err}"),
        )
    })?;
    writer.write_all(encoded.as_bytes())?;
    writer.write_all(b"\n")
}

fn normalize_path_key(path: &Path) -> String {
    path.to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

fn dedup_tag_ids(tag_ids: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(tag_ids.len());
    for id in tag_ids {
        let trimmed = id.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_owned()) {
            out.push(trimmed.to_owned());
        }
    }
    out
}
