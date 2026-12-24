//! Persistent File Drop Shelf & Rich Clipboard History store with atomic JSON writes.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use shell_island_core::{
    ClipboardItem, ClipboardKind, ShelfClipSnapshot, ShelfFileEntry, ShelfSubTab,
};
use uuid::Uuid;

/// Maximum number of unpinned clipboard history items retained (pinned items are kept separately).
pub const MAX_UNPINNED_CLIPS: usize = 30;

/// Maximum Unicode scalar values preserved in a single clipboard preview line.
pub const MAX_PREVIEW_CHARS: usize = 160;

/// Default JSON file name persisted under `%APPDATA%\rune-mac-shell\`.
pub const DEFAULT_STORAGE_FILE_NAME: &str = "island_shelf.json";

/// Image file extensions automatically recognized for shelf previews, OCR, and desktop pinning.
pub const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "gif"];

const SCHEMA_VERSION: u32 = 1;

const fn default_schema_version() -> u32 {
    SCHEMA_VERSION
}

const fn default_true() -> bool {
    true
}

/// Returns the default persistence path (`%APPDATA%\rune-mac-shell\island_shelf.json`).
pub fn default_storage_path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("rune-mac-shell").join(DEFAULT_STORAGE_FILE_NAME)
}

/// Returns the default clipboard image thumbnail directory
/// (`%APPDATA%\rune-mac-shell\clipboard_thumbs`).
pub fn default_clipboard_thumbs_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("rune-mac-shell").join("clipboard_thumbs")
}

/// Returns `true` when `ext` (with or without a leading `.`) is a supported image extension.
pub fn is_image_extension(ext: &str) -> bool {
    let clean = ext.trim().trim_start_matches('.');
    IMAGE_EXTENSIONS
        .iter()
        .any(|candidate| candidate.eq_ignore_ascii_case(clean))
}

/// Normalizes a Windows path string into a case-insensitive deduplication key.
pub fn normalize_path_key(path: &str) -> String {
    let mut normalized = path.trim().replace('/', "\\");
    while normalized.len() > 3 && normalized.ends_with('\\') {
        normalized.pop();
    }
    normalized.to_ascii_lowercase()
}

/// Computes lowercase hex SHA-256 over arbitrary raw bytes (e.g., clipboard BMP payloads).
pub fn bytes_sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

/// Computes lowercase hex SHA-256 over a clipboard kind tag and payload for content deduplication.
pub fn content_sha256_hex(kind: ClipboardKind, payload: &str) -> String {
    let mut hasher = Sha256::new();
    let tag: &[u8] = match kind {
        ClipboardKind::Text => b"text:",
        ClipboardKind::ImageThumb => b"image:",
    };
    hasher.update(tag);
    hasher.update(payload.as_bytes());
    let digest = hasher.finalize();

    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

/// Collapses line breaks/tabs into single spaces and safely truncates UTF-8 text to `max_chars`.
pub fn build_text_preview(text: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let mut collapsed = String::new();
    let mut prev_space = true;
    let mut count = 0usize;
    let mut truncated = false;

    for ch in text.chars() {
        let is_ws = ch.is_whitespace();
        if is_ws {
            if !prev_space {
                if count >= max_chars {
                    truncated = true;
                    break;
                }
                collapsed.push(' ');
                count += 1;
                prev_space = true;
            }
            continue;
        }
        if count >= max_chars {
            truncated = true;
            break;
        }
        collapsed.push(ch);
        count += 1;
        prev_space = false;
    }

    let trimmed = collapsed.trim_end();
    if truncated {
        let mut out = trimmed.to_owned();
        if out.chars().count() >= max_chars {
            out.pop();
        }
        out.push('…');
        out
    } else {
        trimmed.to_owned()
    }
}

/// Formats a concise preview caption for a captured `CF_HDROP` file/folder path list.
pub fn build_files_preview(paths: &[String]) -> String {
    let names: Vec<&str> = paths
        .iter()
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|p| {
            Path::new(p)
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|n| !n.is_empty())
                .unwrap_or(p)
        })
        .collect();
    match names.as_slice() {
        [] => String::new(),
        [only] => build_text_preview(&format!("[文件] {only}"), MAX_PREVIEW_CHARS),
        [first, second] => build_text_preview(
            &format!("[2 个文件] {first}, {second}"),
            MAX_PREVIEW_CHARS,
        ),
        [first, second, ..] => build_text_preview(
            &format!("[{} 个文件] {first}, {second} 等", names.len()),
            MAX_PREVIEW_CHARS,
        ),
    }
}

/// Returns the current Unix timestamp in seconds.
pub fn current_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct PersistedShelfFile {
    #[serde(default = "default_schema_version")]
    pub(crate) version: u32,
    #[serde(default)]
    pub(crate) active_tab: ShelfSubTab,
    #[serde(default)]
    pub(crate) files: Vec<ShelfFileEntry>,
    #[serde(default)]
    pub(crate) clipboard_items: Vec<ClipboardItem>,
    #[serde(default = "default_true")]
    pub(crate) clipboard_enabled: bool,
}

impl PersistedShelfFile {
    /// Atomically writes the snapshot as pretty JSON via sibling temp file + rename.
    ///
    /// Deliberately omits blocking `file.sync_all()` (`FlushFileBuffers`) on routine interactive
    /// writes while keeping temp-file + rename atomicity to prevent half-written JSON files.
    pub(crate) fn write_to_file(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create shelf dir {}: {e}", parent.display()))?;
        }
        let json = serde_json::to_vec_pretty(self)
            .map_err(|e| format!("failed to serialize shelf store: {e}"))?;
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(DEFAULT_STORAGE_FILE_NAME);
        let tmp_path = path.with_file_name(format!(
            "{file_name}.{}.{}.tmp",
            std::process::id(),
            Uuid::new_v4()
        ));
        let write_result = File::create(&tmp_path)
            .and_then(|mut file| file.write_all(&json))
            .map_err(|e| format!("failed to write temp shelf file {}: {e}", tmp_path.display()));
        if let Err(err) = write_result {
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }
        if let Err(err) = fs::rename(&tmp_path, path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("failed to replace shelf store {}: {err}", path.display()));
        }
        Ok(())
    }

    pub(crate) fn referenced_thumb_names(&self) -> HashSet<String> {
        self.clipboard_items
            .iter()
            .filter(|it| it.kind == ClipboardKind::ImageThumb)
            .filter_map(|it| {
                Path::new(&it.payload)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(str::to_ascii_lowercase)
            })
            .collect()
    }
}

/// Removes unreferenced `clip_*.bmp` / `clip_*.png` files inside `clipboard_thumbs/` off-lock
/// using an immutable persisted snapshot.
pub(crate) fn gc_orphan_clipboard_thumbs_for_snapshot(
    storage_path: &Path,
    snapshot: &PersistedShelfFile,
) {
    let dir = storage_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|parent| parent.join("clipboard_thumbs"))
        .unwrap_or_else(default_clipboard_thumbs_dir);
    let Ok(entries) = fs::read_dir(&dir) else {
        return;
    };
    let referenced = snapshot.referenced_thumb_names();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        let is_managed_thumb =
            lower.starts_with("clip_") && (lower.ends_with(".bmp") || lower.ends_with(".png"));
        if is_managed_thumb && !referenced.contains(&lower) {
            let _ = fs::remove_file(&path);
        }
    }
}

pub(crate) struct PersistRequest {
    pub(crate) path: PathBuf,
    pub(crate) snapshot: PersistedShelfFile,
    pub(crate) gc_thumbs: bool,
}

struct PendingPersist {
    request: Option<PersistRequest>,
    deadline: Option<Instant>,
    scheduled_gen: u64,
    completed_gen: u64,
    last_result: Result<(), String>,
    worker_running: bool,
    shutting_down: bool,
}

type PersistCompleteCallback = Arc<dyn Fn(Result<(), String>) + Send + Sync>;

/// Single lazy-started background persistence worker for [`crate::ShelfService`].
///
/// Coalesces bursty shelf/clipboard mutations off the caller's lock and flushes deterministically
/// on [`Self::flush`] or [`Self::shutdown_and_join`].
pub(crate) struct AsyncShelfPersister {
    state: Mutex<PendingPersist>,
    cv: Condvar,
    worker: Mutex<Option<JoinHandle<()>>>,
    debounce: Duration,
    on_complete: PersistCompleteCallback,
    #[cfg(test)]
    gc_runs: std::sync::atomic::AtomicUsize,
}

impl AsyncShelfPersister {
    pub(crate) const DEFAULT_DEBOUNCE: Duration = Duration::from_millis(120);

    pub(crate) fn new(debounce: Duration, on_complete: PersistCompleteCallback) -> Self {
        Self {
            state: Mutex::new(PendingPersist {
                request: None,
                deadline: None,
                scheduled_gen: 0,
                completed_gen: 0,
                last_result: Ok(()),
                worker_running: false,
                shutting_down: false,
            }),
            cv: Condvar::new(),
            worker: Mutex::new(None),
            debounce,
            on_complete,
            #[cfg(test)]
            gc_runs: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    pub(crate) fn enqueue(self: &Arc<Self>, mut req: PersistRequest) {
        let need_spawn = {
            let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            let merged_gc =
                req.gc_thumbs || st.request.as_ref().is_some_and(|prev| prev.gc_thumbs);
            req.gc_thumbs = merged_gc;
            if st.request.is_none() || st.deadline.is_some() {
                st.deadline = Some(Instant::now() + self.debounce);
            }
            st.request = Some(req);
            st.scheduled_gen += 1;
            st.shutting_down = false;
            let spawn = !st.worker_running;
            self.cv.notify_all();
            spawn
        };
        if need_spawn {
            self.ensure_worker_started();
        }
    }

    pub(crate) fn flush(self: &Arc<Self>) -> Result<(), String> {
        loop {
            let inline_job = {
                let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                let target = st.scheduled_gen;
                if st.completed_gen >= target {
                    return st.last_result.clone();
                }
                st.deadline = None;
                self.cv.notify_all();
                if st.worker_running {
                    while st.completed_gen < target && st.worker_running {
                        st = self.cv.wait(st).unwrap_or_else(PoisonError::into_inner);
                    }
                    if st.completed_gen >= target {
                        return st.last_result.clone();
                    }
                }
                st.request.take().map(|req| (req, st.scheduled_gen))
            };
            if let Some((req, generation)) = inline_job {
                self.execute_request(req, generation);
            } else {
                let st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                return st.last_result.clone();
            }
        }
    }

    pub(crate) fn shutdown_and_join(self: &Arc<Self>) {
        let _ = self.flush();
        let join_handle = {
            let mut slot = self.worker.lock().unwrap_or_else(PoisonError::into_inner);
            let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            st.deadline = None;
            st.shutting_down = true;
            self.cv.notify_all();
            drop(st);
            slot.take()
        };
        if let Some(join_handle) = join_handle {
            let _ = join_handle.join();
        }
        let _ = self.flush();
    }

    #[cfg(test)]
    pub(crate) fn has_pending(&self) -> bool {
        let st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        st.request.is_some() || st.completed_gen < st.scheduled_gen
    }

    #[cfg(test)]
    pub(crate) fn gc_run_count(&self) -> usize {
        self.gc_runs.load(std::sync::atomic::Ordering::Acquire)
    }

    fn ensure_worker_started(self: &Arc<Self>) {
        let mut slot = self.worker.lock().unwrap_or_else(PoisonError::into_inner);
        {
            let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if st.worker_running || st.request.is_none() || st.shutting_down {
                return;
            }
            st.worker_running = true;
        }
        if let Some(prev_handle) = slot.take() {
            let _ = prev_handle.join();
        }
        let queue = Arc::clone(self);
        match thread::Builder::new()
            .name("nanoisland-shelf-persist".to_owned())
            .spawn(move || queue.worker_loop())
        {
            Ok(join_handle) => {
                *slot = Some(join_handle);
            }
            Err(_) => {
                {
                    let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                    st.worker_running = false;
                    self.cv.notify_all();
                }
                drop(slot);
                let _ = self.flush();
            }
        }
    }

    fn worker_loop(&self) {
        loop {
            let job = {
                let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
                loop {
                    if st.request.is_some() {
                        if !st.shutting_down
                            && let Some(deadline) = st.deadline
                        {
                            let remaining = deadline.saturating_duration_since(Instant::now());
                            if !remaining.is_zero() {
                                (st, _) = self
                                    .cv
                                    .wait_timeout(st, remaining)
                                    .unwrap_or_else(PoisonError::into_inner);
                                continue;
                            }
                        }
                        let req = st.request.take().expect("pending shelf persist request");
                        let generation = st.scheduled_gen;
                        st.deadline = None;
                        break Some((req, generation));
                    }
                    if st.shutting_down {
                        st.worker_running = false;
                        self.cv.notify_all();
                        break None;
                    }
                    st = self.cv.wait(st).unwrap_or_else(PoisonError::into_inner);
                }
            };
            let Some((req, generation)) = job else {
                break;
            };
            self.execute_request(req, generation);
        }
    }

    fn execute_request(&self, req: PersistRequest, generation: u64) {
        let result = req.snapshot.write_to_file(&req.path);
        if req.gc_thumbs {
            gc_orphan_clipboard_thumbs_for_snapshot(&req.path, &req.snapshot);
            #[cfg(test)]
            self.gc_runs
                .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        }
        (self.on_complete)(result.clone());
        let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if generation > st.completed_gen {
            st.completed_gen = generation;
        }
        st.last_result = result;
        self.cv.notify_all();
    }
}

#[derive(Debug, Clone)]
struct StoredClip {
    item: ClipboardItem,
    sha256: String,
}

/// In-memory domain store for the File Drop Shelf and Rich Clipboard History.
#[derive(Debug, Clone)]
pub struct ShelfStore {
    active_tab: ShelfSubTab,
    files: Vec<ShelfFileEntry>,
    clips: Vec<StoredClip>,
    clipboard_enabled: bool,
    last_feedback: Option<String>,
    image_thumb_gc_needed: bool,
}

impl Default for ShelfStore {
    fn default() -> Self {
        Self::new()
    }
}

impl ShelfStore {
    /// Creates a fresh empty store with clipboard recording enabled.
    pub fn new() -> Self {
        Self {
            active_tab: ShelfSubTab::Shelf,
            files: Vec::new(),
            clips: Vec::new(),
            clipboard_enabled: true,
            last_feedback: None,
            image_thumb_gc_needed: false,
        }
    }

    /// Loads persisted shelf & clipboard data from `path`.
    /// Returns a fresh empty store if `path` does not exist yet.
    pub fn load_from_file(path: &Path) -> Result<Self, String> {
        if !path.exists() {
            return Ok(Self::new());
        }
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("failed to read shelf store {}: {e}", path.display()))?;
        let persisted: PersistedShelfFile = serde_json::from_str(&raw)
            .map_err(|e| format!("failed to parse shelf store {}: {e}", path.display()))?;
        if persisted.version > SCHEMA_VERSION {
            return Err(format!(
                "unsupported shelf store schema version {} (max {})",
                persisted.version, SCHEMA_VERSION
            ));
        }

        let mut seen_paths = HashSet::new();
        let mut files = Vec::with_capacity(persisted.files.len());
        for entry in persisted.files {
            let key = normalize_path_key(&entry.path);
            if !key.is_empty() && seen_paths.insert(key) {
                files.push(entry);
            }
        }

        let mut seen_hashes = HashSet::new();
        let mut clips = Vec::with_capacity(persisted.clipboard_items.len());
        for item in persisted.clipboard_items {
            let sha256 = content_sha256_hex(item.kind, &item.payload);
            if seen_hashes.insert(sha256.clone()) {
                clips.push(StoredClip { item, sha256 });
            }
        }

        let mut store = Self {
            active_tab: persisted.active_tab,
            files,
            clips,
            clipboard_enabled: persisted.clipboard_enabled,
            last_feedback: None,
            image_thumb_gc_needed: false,
        };
        store.normalize_clipboard_order_and_cap();
        Ok(store)
    }

    /// Captures a lightweight, serializable snapshot of the current store state without
    /// performing JSON encoding or disk I/O.
    pub(crate) fn persisted_snapshot(&self) -> PersistedShelfFile {
        PersistedShelfFile {
            version: SCHEMA_VERSION,
            active_tab: self.active_tab,
            files: self.files.clone(),
            clipboard_items: self.clipboard_items(),
            clipboard_enabled: self.clipboard_enabled,
        }
    }

    /// Returns `true` (and resets the flag) if an `ImageThumb` clipboard entry was deleted or
    /// evicted since the last persistence snapshot.
    pub(crate) fn take_image_thumb_gc_needed(&mut self) -> bool {
        std::mem::replace(&mut self.image_thumb_gc_needed, false)
    }

    /// Atomically persists the store as pretty JSON to `path` via write-temp + rename.
    pub fn save_to_file(&self, path: &Path) -> Result<(), String> {
        self.persisted_snapshot().write_to_file(path)
    }

    /// Emits a read-only UI snapshot matching `shell-island-core`.
    pub fn snapshot(&self) -> ShelfClipSnapshot {
        ShelfClipSnapshot {
            active_tab: self.active_tab,
            files: self.files.clone(),
            clipboard_items: self.clipboard_items(),
            clipboard_enabled: self.clipboard_enabled,
            last_feedback: self.last_feedback.clone(),
        }
    }

    pub fn active_tab(&self) -> ShelfSubTab {
        self.active_tab
    }
    pub fn set_active_tab(&mut self, tab: ShelfSubTab) {
        self.active_tab = tab;
    }
    pub fn clipboard_enabled(&self) -> bool {
        self.clipboard_enabled
    }
    pub fn set_clipboard_enabled(&mut self, enabled: bool) {
        self.clipboard_enabled = enabled;
    }
    pub fn set_feedback(&mut self, message: impl Into<String>) {
        let msg = message.into();
        self.last_feedback = (!msg.trim().is_empty()).then_some(msg);
    }
    pub fn clear_feedback(&mut self) {
        self.last_feedback = None;
    }

    /// Stages one or more file/folder paths, deduplicating case-insensitively and inspecting
    /// disk metadata for directory status, image extension, and file size.
    pub fn add_files<I, S>(&mut self, paths: I) -> usize
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.add_files_at(paths, current_unix_secs())
    }

    /// Deterministic timestamp variant of [`Self::add_files`].
    pub fn add_files_at<I, S>(&mut self, paths: I, now_secs: i64) -> usize
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut existing_keys: HashSet<String> = self
            .files
            .iter()
            .map(|entry| normalize_path_key(&entry.path))
            .collect();

        let mut added = Vec::new();
        for raw in paths {
            let trimmed = raw.as_ref().trim();
            if trimmed.is_empty() {
                continue;
            }
            let key = normalize_path_key(trimmed);
            if !existing_keys.insert(key) {
                continue;
            }
            added.push(build_shelf_file_entry(trimmed, now_secs));
        }

        let count = added.len();
        if count > 0 {
            added.append(&mut self.files);
            self.files = added;
        }
        count
    }

    /// Removes a staged file record by entry id or normalized path. Never deletes source files.
    pub fn remove_file(&mut self, id_or_path: &str) -> Option<ShelfFileEntry> {
        let idx = self.find_file_index(id_or_path)?;
        Some(self.files.remove(idx))
    }

    /// Clears all staged file records without touching files on disk.
    pub fn clear_files(&mut self) -> usize {
        let count = self.files.len();
        self.files.clear();
        count
    }

    /// Looks up a staged file entry by entry id or normalized path.
    pub fn find_file(&self, id_or_path: &str) -> Option<&ShelfFileEntry> {
        let idx = self.find_file_index(id_or_path)?;
        self.files.get(idx)
    }

    pub fn files(&self) -> &[ShelfFileEntry] {
        &self.files
    }

    /// Exports staged paths in display order for syncing to NanoFiles Drop Shelf or NanoArchive.
    pub fn export_drop_shelf_paths(&self) -> Vec<String> {
        self.files.iter().map(|entry| entry.path.clone()).collect()
    }

    /// Records a text clipboard entry if recording is enabled and the text is non-blank.
    pub fn record_clipboard_text(&mut self, text: &str, source_app: &str) -> Option<ClipboardItem> {
        self.record_clipboard_text_at(text, source_app, current_unix_secs())
    }

    /// Deterministic timestamp variant of [`Self::record_clipboard_text`].
    pub fn record_clipboard_text_at(
        &mut self,
        text: &str,
        source_app: &str,
        now_secs: i64,
    ) -> Option<ClipboardItem> {
        if !self.clipboard_enabled || text.trim().is_empty() {
            return None;
        }
        let preview = build_text_preview(text, MAX_PREVIEW_CHARS);
        Some(self.upsert_clip(
            ClipboardKind::Text,
            preview,
            text.to_owned(),
            source_app.trim().to_owned(),
            now_secs,
        ))
    }

    /// Records an image thumbnail clipboard entry (cached PNG path + dimension caption).
    pub fn record_clipboard_image(
        &mut self,
        image_path: &str,
        caption: &str,
        source_app: &str,
    ) -> Option<ClipboardItem> {
        self.record_clipboard_image_at(image_path, caption, source_app, current_unix_secs())
    }

    /// Deterministic timestamp variant of [`Self::record_clipboard_image`].
    pub fn record_clipboard_image_at(
        &mut self,
        image_path: &str,
        caption: &str,
        source_app: &str,
        now_secs: i64,
    ) -> Option<ClipboardItem> {
        let clean_path = image_path.trim();
        if !self.clipboard_enabled || clean_path.is_empty() {
            return None;
        }
        let preview = if caption.trim().is_empty() {
            Path::new(clean_path)
                .file_name()
                .and_then(|n| n.to_str())
                .map_or_else(|| "Image".to_owned(), ToOwned::to_owned)
        } else {
            build_text_preview(caption, MAX_PREVIEW_CHARS)
        };
        Some(self.upsert_clip(
            ClipboardKind::ImageThumb,
            preview,
            clean_path.to_owned(),
            source_app.trim().to_owned(),
            now_secs,
        ))
    }

    /// Records an Explorer/Shell file list (`CF_HDROP`) into clipboard history.
    pub fn record_clipboard_files(
        &mut self,
        paths: &[String],
        source_app: &str,
    ) -> Option<ClipboardItem> {
        self.record_clipboard_files_at(paths, source_app, current_unix_secs())
    }

    /// Deterministic timestamp variant of [`Self::record_clipboard_files`].
    pub fn record_clipboard_files_at(
        &mut self,
        paths: &[String],
        source_app: &str,
        now_secs: i64,
    ) -> Option<ClipboardItem> {
        if !self.clipboard_enabled {
            return None;
        }
        let clean: Vec<String> = paths
            .iter()
            .map(|p| p.trim().to_owned())
            .filter(|p| !p.is_empty())
            .collect();
        if clean.is_empty() {
            return None;
        }
        let preview = build_files_preview(&clean);
        let payload = clean.join("\n");
        Some(self.upsert_clip(
            ClipboardKind::Text,
            preview,
            payload,
            source_app.trim().to_owned(),
            now_secs,
        ))
    }

    /// Toggles the pinned state of a clipboard item and returns its new pinned state.
    pub fn toggle_pin_clip(&mut self, clip_id: &str) -> Option<bool> {
        let pos = self.clips.iter().position(|c| c.item.id == clip_id)?;
        let new_pinned = !self.clips[pos].item.pinned;
        self.clips[pos].item.pinned = new_pinned;
        self.normalize_clipboard_order_and_cap();
        Some(new_pinned)
    }

    /// Deletes a clipboard history entry by id.
    pub fn delete_clip(&mut self, clip_id: &str) -> Option<ClipboardItem> {
        let pos = self.clips.iter().position(|c| c.item.id == clip_id)?;
        let removed = self.clips.remove(pos).item;
        if removed.kind == ClipboardKind::ImageThumb {
            self.image_thumb_gc_needed = true;
        }
        Some(removed)
    }

    /// Clears all unpinned clipboard history items while keeping every pinned item intact.
    pub fn clear_unpinned_clips(&mut self) -> usize {
        let before = self.clips.len();
        let mut removed_image = false;
        self.clips.retain(|c| {
            if c.item.pinned {
                true
            } else {
                if c.item.kind == ClipboardKind::ImageThumb {
                    removed_image = true;
                }
                false
            }
        });
        if removed_image {
            self.image_thumb_gc_needed = true;
        }
        before - self.clips.len()
    }

    /// Finds a clipboard history item by id.
    pub fn find_clip(&self, clip_id: &str) -> Option<&ClipboardItem> {
        self.clips
            .iter()
            .find(|c| c.item.id == clip_id)
            .map(|c| &c.item)
    }

    /// Returns ordered clipboard items (pinned first, then recent unpinned).
    pub fn clipboard_items(&self) -> Vec<ClipboardItem> {
        self.clips.iter().map(|c| c.item.clone()).collect()
    }

    fn find_file_index(&self, id_or_path: &str) -> Option<usize> {
        if let Some(idx) = self.files.iter().position(|entry| entry.id == id_or_path) {
            return Some(idx);
        }
        let target_key = normalize_path_key(id_or_path);
        if target_key.is_empty() {
            return None;
        }
        self.files
            .iter()
            .position(|entry| normalize_path_key(&entry.path) == target_key)
    }

    fn upsert_clip(
        &mut self,
        kind: ClipboardKind,
        preview: String,
        payload: String,
        source_app: String,
        now_secs: i64,
    ) -> ClipboardItem {
        let sha256 = content_sha256_hex(kind, &payload);
        let entry = if let Some(pos) = self.clips.iter().position(|c| c.sha256 == sha256) {
            let mut existing = self.clips.remove(pos);
            existing.item.preview = preview;
            existing.item.payload = payload;
            if !source_app.is_empty() {
                existing.item.source_app = source_app;
            }
            existing.item.captured_unix_secs = now_secs;
            existing
        } else {
            StoredClip {
                item: ClipboardItem {
                    id: Uuid::new_v4().to_string(),
                    kind,
                    preview,
                    payload,
                    source_app,
                    pinned: false,
                    captured_unix_secs: now_secs,
                },
                sha256,
            }
        };

        let result = entry.item.clone();
        self.clips.insert(0, entry);
        self.normalize_clipboard_order_and_cap();
        result
    }

    fn normalize_clipboard_order_and_cap(&mut self) {
        self.clips.sort_by(|a, b| {
            b.item
                .pinned
                .cmp(&a.item.pinned)
                .then_with(|| b.item.captured_unix_secs.cmp(&a.item.captured_unix_secs))
        });

        let mut unpinned_seen = 0usize;
        let mut evicted_image = false;
        self.clips.retain(|entry| {
            if entry.item.pinned {
                return true;
            }
            unpinned_seen += 1;
            let keep = unpinned_seen <= MAX_UNPINNED_CLIPS;
            if !keep && entry.item.kind == ClipboardKind::ImageThumb {
                evicted_image = true;
            }
            keep
        });
        if evicted_image {
            self.image_thumb_gc_needed = true;
        }
    }
}

fn build_shelf_file_entry(raw_path: &str, added_unix_secs: i64) -> ShelfFileEntry {
    let path = Path::new(raw_path);
    let metadata = fs::metadata(path).ok();
    let is_dir = metadata.as_ref().is_some_and(fs::Metadata::is_dir);
    let size_bytes = if is_dir {
        0
    } else {
        metadata.as_ref().map_or(0, fs::Metadata::len)
    };
    let extension = if is_dir {
        String::new()
    } else {
        path.extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default()
    };
    let is_image = !is_dir && is_image_extension(&extension);
    let display_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty())
        .unwrap_or(raw_path)
        .to_owned();

    ShelfFileEntry {
        id: Uuid::new_v4().to_string(),
        path: raw_path.to_owned(),
        display_name,
        extension,
        is_dir,
        is_image,
        size_bytes,
        added_unix_secs,
    }
}
