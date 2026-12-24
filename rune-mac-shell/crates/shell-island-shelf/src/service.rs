//! Thread-safe `ShelfService` implementing `IslandServiceProvider`, optional zero-CPU
//! `GetClipboardSequenceNumber` polling, and NanoDock ecosystem bridge hooks.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, RwLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use shell_island_core::{
    ClipboardItem, ClipboardKind, IslandAction, IslandModuleId, IslandServiceProvider,
    IslandServiceStatus, ShelfAction, ShelfClipSnapshot,
};

use crate::clipboard_win::{
    ClipboardBackend, ClipboardReadOutcome, Win32ClipboardBackend, image_file_to_dib,
};
use crate::store::{
    ShelfStore, bytes_sha256_hex, default_clipboard_thumbs_dir, default_storage_path,
};

type ChangeCallback = Arc<dyn Fn() + Send + Sync>;

const DEFAULT_POLL_INTERVAL: Duration = Duration::from_millis(350);

/// Ecosystem callback bridge injected by `shell-app` for NanoArchive, NanoFiles, NanoShot,
/// and OS file launching while keeping `shell-island-shelf` decoupled.
pub trait ShelfEcosystemBridge: Send + Sync {
    /// Opens a staged file or folder with the default OS handler.
    fn open_file(&self, _path: &str) -> Result<String, String> {
        Err("文件打开桥接未配置".to_owned())
    }
    /// Reveals a staged file or folder inside NanoFiles.
    fn reveal_in_nano_files(&self, _path: &str) -> Result<String, String> {
        Err("NanoFiles 定位桥接未配置".to_owned())
    }
    /// Packs the staged files into an archive via `shell-archive` (NanoArchive).
    fn pack_files_archive(&self, _paths: &[String], _format: &str) -> Result<String, String> {
        Err("NanoArchive 打包桥接未配置".to_owned())
    }
    /// Pushes staged file paths into the NanoFiles left Drop Shelf.
    fn sync_to_nano_files_shelf(&self, _paths: &[String]) -> Result<String, String> {
        Err("NanoFiles 暂存架同步桥接未配置".to_owned())
    }
    /// Runs offline WinRT OCR (`shell-capture` / NanoShot) on an image path.
    fn ocr_extract_text(&self, _image_path: &str) -> Result<String, String> {
        Err("NanoShot OCR 桥接未配置".to_owned())
    }
    /// Pins an image onto the desktop via NanoShot Pin-on-Top.
    fn pin_image_to_desktop(&self, _image_path: &str) -> Result<String, String> {
        Err("NanoShot 桌面贴图桥接未配置".to_owned())
    }
}

/// Fallback bridge used until `shell-app` injects real ecosystem handlers.
#[derive(Debug, Default)]
pub struct NoopShelfBridge;

impl ShelfEcosystemBridge for NoopShelfBridge {}

struct ShelfServiceInner {
    store: ShelfStore,
    storage_path: Option<PathBuf>,
    last_clip_seq: u32,
    healthy: bool,
    status_message: String,
}

/// Decoupled NanoIsland File Drop Shelf & Rich Clipboard History service.
pub struct ShelfService {
    inner: Arc<Mutex<ShelfServiceInner>>,
    clipboard: Arc<dyn ClipboardBackend>,
    bridge: Arc<RwLock<Arc<dyn ShelfEcosystemBridge>>>,
    on_change: Arc<RwLock<Option<ChangeCallback>>>,
    running: Arc<AtomicBool>,
    wake_mu: Arc<Mutex<()>>,
    wake_cv: Arc<Condvar>,
    poll_interval: Duration,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl ShelfService {
    /// Creates a service persisted at `storage_path` (or purely in-memory when `None`).
    /// Starts with zero background threads until [`IslandServiceProvider::start`] is called.
    pub fn new(storage_path: Option<PathBuf>) -> Self {
        Self::with_components(
            storage_path,
            Arc::new(Win32ClipboardBackend),
            Arc::new(NoopShelfBridge),
            DEFAULT_POLL_INTERVAL,
        )
    }

    /// Creates a service persisted at `%APPDATA%\rune-mac-shell\island_shelf.json`.
    pub fn new_default() -> Self {
        Self::new(Some(default_storage_path()))
    }

    /// Creates a service with explicit clipboard backend, ecosystem bridge, and poll interval.
    pub fn with_components(
        storage_path: Option<PathBuf>,
        clipboard: Arc<dyn ClipboardBackend>,
        bridge: Arc<dyn ShelfEcosystemBridge>,
        poll_interval: Duration,
    ) -> Self {
        let (store, healthy, status_message) = match &storage_path {
            Some(path) => match ShelfStore::load_from_file(path) {
                Ok(loaded) => (loaded, true, "shelf store loaded".to_owned()),
                Err(err) => (
                    ShelfStore::new(),
                    false,
                    format!("shelf store load fallback: {err}"),
                ),
            },
            None => (ShelfStore::new(), true, "in-memory shelf ready".to_owned()),
        };

        let initial_seq = clipboard.sequence_number();
        let inner = ShelfServiceInner {
            store,
            storage_path,
            last_clip_seq: initial_seq,
            healthy,
            status_message,
        };

        Self {
            inner: Arc::new(Mutex::new(inner)),
            clipboard,
            bridge: Arc::new(RwLock::new(bridge)),
            on_change: Arc::new(RwLock::new(None)),
            running: Arc::new(AtomicBool::new(false)),
            wake_mu: Arc::new(Mutex::new(())),
            wake_cv: Arc::new(Condvar::new()),
            poll_interval: poll_interval.max(Duration::from_millis(20)),
            worker: Mutex::new(None),
        }
    }

    /// Injects or replaces the external ecosystem bridge after service construction.
    pub fn set_bridge(&self, bridge: Arc<dyn ShelfEcosystemBridge>) {
        let mut guard = self.bridge.write().unwrap_or_else(PoisonError::into_inner);
        *guard = bridge;
    }

    /// Registers a callback invoked immediately whenever clipboard polling records a new item.
    pub fn set_on_change<F>(&self, cb: F)
    where
        F: Fn() + Send + Sync + 'static,
    {
        let mut guard = self
            .on_change
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        *guard = Some(Arc::new(cb));
    }

    /// Emits a read-only UI snapshot of the shelf and clipboard history.
    pub fn snapshot(&self) -> ShelfClipSnapshot {
        self.lock_inner().store.snapshot()
    }

    /// Adds file or directory paths to the shelf, persisting changes atomically.
    pub fn add_files(&self, paths: Vec<String>) -> usize {
        let mut inner = self.lock_inner();
        let added = inner.store.add_files(paths);
        if added > 0 {
            inner.store.set_feedback(format!("已暂存 {added} 项文件"));
            let _ = persist_locked(&mut inner);
        } else {
            inner.store.set_feedback("没有新增文件（已去重或路径为空）");
        }
        added
    }

    /// Removes a staged file entry by id or path without touching the file on disk.
    pub fn remove_file(&self, id_or_path: &str) -> bool {
        let mut inner = self.lock_inner();
        let removed = inner.store.remove_file(id_or_path);
        if let Some(entry) = removed {
            inner
                .store
                .set_feedback(format!("已移除暂存：{}", entry.display_name));
            let _ = persist_locked(&mut inner);
            true
        } else {
            false
        }
    }

    /// Clears all staged file entries without deleting source files on disk.
    pub fn clear_files(&self) -> usize {
        let mut inner = self.lock_inner();
        let count = inner.store.clear_files();
        if count > 0 {
            inner.store.set_feedback(format!("已清空 {count} 项暂存记录"));
            let _ = persist_locked(&mut inner);
        }
        count
    }

    /// Exports staged paths for NanoFiles Drop Shelf or NanoArchive packaging.
    pub fn export_drop_shelf_paths(&self) -> Vec<String> {
        self.lock_inner().store.export_drop_shelf_paths()
    }

    /// Records a text entry into clipboard history and persists atomically.
    pub fn record_clipboard_text(&self, text: &str, source_app: &str) -> Option<ClipboardItem> {
        let mut inner = self.lock_inner();
        let item = inner.store.record_clipboard_text(text, source_app)?;
        let _ = persist_locked(&mut inner);
        Some(item)
    }

    /// Records an image thumbnail entry into clipboard history and persists atomically.
    pub fn record_clipboard_image(
        &self,
        image_path: &str,
        caption: &str,
        source_app: &str,
    ) -> Option<ClipboardItem> {
        let mut inner = self.lock_inner();
        let item = inner
            .store
            .record_clipboard_image(image_path, caption, source_app)?;
        let _ = persist_locked(&mut inner);
        Some(item)
    }

    /// Records a captured file/folder path list (`CF_HDROP`) into clipboard history.
    pub fn record_clipboard_files(
        &self,
        paths: &[String],
        source_app: &str,
    ) -> Option<ClipboardItem> {
        let mut inner = self.lock_inner();
        let item = inner.store.record_clipboard_files(paths, source_app)?;
        let _ = persist_locked(&mut inner);
        Some(item)
    }

    /// Enables or disables automatic clipboard history recording.
    pub fn set_clipboard_enabled(&self, enabled: bool) {
        {
            let mut inner = self.lock_inner();
            inner.store.set_clipboard_enabled(enabled);
            if enabled {
                inner.last_clip_seq = self.clipboard.sequence_number();
            }
            let msg = if enabled {
                "剪贴板录制已开启"
            } else {
                "剪贴板录制已暂停"
            };
            inner.store.set_feedback(msg);
            let _ = persist_locked(&mut inner);
        }
        self.wake_cv.notify_all();
    }

    /// Returns whether clipboard history recording is currently enabled.
    pub fn clipboard_enabled(&self) -> bool {
        self.lock_inner().store.clipboard_enabled()
    }

    /// Checks `GetClipboardSequenceNumber` once and captures new non-sensitive clipboard text or
    /// images. Returns `true` when a new item was recorded into history.
    pub fn poll_clipboard_once(&self) -> bool {
        poll_clipboard_step(&self.inner, &self.clipboard, &self.on_change)
    }

    /// Forces an immediate clipboard capture pass regardless of `last_clip_seq`.
    /// Returns `true` when an item was recorded into history.
    pub fn capture_clipboard_now(&self) -> bool {
        poll_clipboard_impl(&self.inner, &self.clipboard, &self.on_change, true)
    }

    /// Explicitly persists the current store to disk (no-op when constructed in-memory).
    pub fn persist(&self) -> Result<(), String> {
        let mut inner = self.lock_inner();
        persist_locked(&mut inner)
    }

    fn lock_inner(&self) -> MutexGuard<'_, ShelfServiceInner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn current_bridge(&self) -> Arc<dyn ShelfEcosystemBridge> {
        Arc::clone(&self.bridge.read().unwrap_or_else(PoisonError::into_inner))
    }

    fn resolve_file_path(&self, id_or_path: &str) -> Option<String> {
        let inner = self.lock_inner();
        if let Some(entry) = inner.store.find_file(id_or_path) {
            return Some(entry.path.clone());
        }
        let trimmed = id_or_path.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    }

    fn resolve_image_path(&self, path_or_clip_id: &str) -> Result<String, String> {
        let inner = self.lock_inner();
        if let Some(clip) = inner.store.find_clip(path_or_clip_id) {
            return match clip.kind {
                ClipboardKind::ImageThumb => Ok(clip.payload.clone()),
                ClipboardKind::Text => Err("该剪贴板项为文本，无法执行图片操作".to_owned()),
            };
        }
        if let Some(entry) = inner.store.find_file(path_or_clip_id) {
            return Ok(entry.path.clone());
        }
        let trimmed = path_or_clip_id.trim();
        if trimmed.is_empty() {
            Err("未提供有效的图片路径或剪贴板 ID".to_owned())
        } else {
            Ok(trimmed.to_owned())
        }
    }

    fn write_clipboard_and_sync_seq(&self, text: &str, ok_feedback: String) {
        match self.clipboard.write_text(text) {
            Ok(()) => {
                let seq = self.clipboard.sequence_number();
                let mut inner = self.lock_inner();
                inner.last_clip_seq = seq;
                inner.store.set_feedback(ok_feedback);
            }
            Err(err) => {
                self.lock_inner()
                    .store
                    .set_feedback(format!("写入剪贴板失败：{err}"));
            }
        }
    }

    fn write_clipboard_dib_and_sync_seq(&self, dib_bytes: &[u8], ok_feedback: String) {
        match self.clipboard.write_dib(dib_bytes) {
            Ok(()) => {
                let seq = self.clipboard.sequence_number();
                let mut inner = self.lock_inner();
                inner.last_clip_seq = seq;
                inner.store.set_feedback(ok_feedback);
            }
            Err(err) => {
                self.lock_inner()
                    .store
                    .set_feedback(format!("写入图片到剪贴板失败：{err}"));
            }
        }
    }

    fn write_clipboard_files_or_text(&self, paths: &[String], raw_payload: &str) {
        match self.clipboard.write_files(paths) {
            Ok(()) => {
                let seq = self.clipboard.sequence_number();
                let mut inner = self.lock_inner();
                inner.last_clip_seq = seq;
                let msg = if paths.len() == 1 {
                    "已还原文件到剪贴板".to_owned()
                } else {
                    format!("已还原 {} 个文件到剪贴板", paths.len())
                };
                inner.store.set_feedback(msg);
            }
            Err(_) => {
                self.write_clipboard_and_sync_seq(raw_payload, "已复制文件路径".to_owned());
            }
        }
    }

    fn apply_bridge_outcome(&self, result: Result<String, String>) {
        let feedback = match result {
            Ok(msg) | Err(msg) => msg,
        };
        self.lock_inner().store.set_feedback(feedback);
    }

    fn run_file_bridge<F>(&self, id_or_path: &str, f: F)
    where
        F: FnOnce(&dyn ShelfEcosystemBridge, &str) -> Result<String, String>,
    {
        let Some(path) = self.resolve_file_path(id_or_path) else {
            self.lock_inner().store.set_feedback("文件路径为空");
            return;
        };
        let bridge = self.current_bridge();
        self.apply_bridge_outcome(f(bridge.as_ref(), &path));
    }

    fn run_image_bridge<F>(&self, path_or_clip_id: &str, f: F)
    where
        F: FnOnce(&dyn ShelfEcosystemBridge, &str) -> Result<String, String>,
    {
        match self.resolve_image_path(path_or_clip_id) {
            Ok(image_path) => {
                let bridge = self.current_bridge();
                self.apply_bridge_outcome(f(bridge.as_ref(), &image_path));
            }
            Err(err) => self.lock_inner().store.set_feedback(err),
        }
    }

    fn run_batch_shelf_bridge<F>(&self, empty_msg: &str, f: F)
    where
        F: FnOnce(&dyn ShelfEcosystemBridge, &[String]) -> Result<String, String>,
    {
        let paths = self.export_drop_shelf_paths();
        if paths.is_empty() {
            self.lock_inner().store.set_feedback(empty_msg);
            return;
        }
        let bridge = self.current_bridge();
        self.apply_bridge_outcome(f(bridge.as_ref(), &paths));
    }

    fn handle_shelf_action(&self, action: &ShelfAction) {
        match action {
            ShelfAction::SwitchTab(tab) => {
                // Pure view-tab toggle: keep in memory without triggering a full-store JSON
                // serialization + `fsync` on the UI thread.
                let mut inner = self.lock_inner();
                inner.store.set_active_tab(*tab);
            }
            ShelfAction::AddFiles(paths) => {
                let _ = self.add_files(paths.clone());
            }
            ShelfAction::OpenFile(id_or_path) => {
                self.run_file_bridge(id_or_path, |b, p| b.open_file(p));
            }
            ShelfAction::RevealInNanoFiles(id_or_path) => {
                self.run_file_bridge(id_or_path, |b, p| b.reveal_in_nano_files(p));
            }
            ShelfAction::CopyFilePath(id_or_path) => {
                let Some(path) = self.resolve_file_path(id_or_path) else {
                    self.lock_inner().store.set_feedback("文件路径为空");
                    return;
                };
                self.write_clipboard_and_sync_seq(&path, "已复制文件路径".to_owned());
            }
            ShelfAction::RemoveFile(id_or_path) => {
                if !self.remove_file(id_or_path) {
                    self.lock_inner().store.set_feedback("未找到对应暂存文件");
                }
            }
            ShelfAction::ClearFiles => {
                let _ = self.clear_files();
            }
            ShelfAction::PackFilesArchive { format } => {
                self.run_batch_shelf_bridge("暂存架为空，无法打包", |b, paths| {
                    b.pack_files_archive(paths, format)
                });
            }
            ShelfAction::SyncToNanoFilesShelf => {
                self.run_batch_shelf_bridge("暂存架为空，无需同步", |b, paths| {
                    b.sync_to_nano_files_shelf(paths)
                });
            }
            ShelfAction::OcrExtractText { path_or_clip_id } => {
                self.run_image_bridge(path_or_clip_id, |b, p| b.ocr_extract_text(p));
            }
            ShelfAction::PinImageToDesktop { path_or_clip_id } => {
                self.run_image_bridge(path_or_clip_id, |b, p| b.pin_image_to_desktop(p));
            }
            ShelfAction::CopyClipItem(_)
            | ShelfAction::TogglePinClipItem(_)
            | ShelfAction::DeleteClipItem(_)
            | ShelfAction::ClearUnpinnedClips => self.handle_clip_action(action),
        }
    }

    fn handle_clip_action(&self, action: &ShelfAction) {
        match action {
            ShelfAction::CopyClipItem(clip_id) => {
                let item = self.lock_inner().store.find_clip(clip_id).cloned();
                let Some(item) = item else {
                    self.lock_inner().store.set_feedback("未找到对应剪贴板条目");
                    return;
                };
                match item.kind {
                    ClipboardKind::ImageThumb => match image_file_to_dib(Path::new(&item.payload)) {
                        Ok(dib_bytes) => {
                            self.write_clipboard_dib_and_sync_seq(
                                &dib_bytes,
                                "已复制图片到剪贴板".to_owned(),
                            );
                        }
                        Err(err) => {
                            self.lock_inner()
                                .store
                                .set_feedback(format!("复制图片失败：{err}"));
                        }
                    },
                    ClipboardKind::Text => {
                        if let Some(paths) = extract_existing_file_paths(&item.payload) {
                            self.write_clipboard_files_or_text(&paths, &item.payload);
                        } else {
                            self.write_clipboard_and_sync_seq(
                                &item.payload,
                                "已重新复制到剪贴板".to_owned(),
                            );
                        }
                    }
                }
            }
            ShelfAction::TogglePinClipItem(clip_id) => {
                let mut inner = self.lock_inner();
                match inner.store.toggle_pin_clip(clip_id) {
                    Some(pinned) => {
                        let msg = if pinned {
                            "已固定剪贴板条目"
                        } else {
                            "已取消固定"
                        };
                        inner.store.set_feedback(msg);
                        let _ = persist_locked(&mut inner);
                    }
                    None => inner.store.set_feedback("未找到对应剪贴板条目"),
                }
            }
            ShelfAction::DeleteClipItem(clip_id) => {
                let mut inner = self.lock_inner();
                if inner.store.delete_clip(clip_id).is_some() {
                    inner.store.set_feedback("已删除剪贴板条目");
                    let _ = persist_locked(&mut inner);
                } else {
                    inner.store.set_feedback("未找到对应剪贴板条目");
                }
            }
            ShelfAction::ClearUnpinnedClips => {
                let mut inner = self.lock_inner();
                let removed = inner.store.clear_unpinned_clips();
                inner
                    .store
                    .set_feedback(format!("已清空 {removed} 条未固定剪贴板记录"));
                if removed > 0 {
                    let _ = persist_locked(&mut inner);
                }
            }
            _ => {}
        }
    }
}

impl IslandServiceProvider for ShelfService {
    fn module_id(&self) -> IslandModuleId {
        IslandModuleId::ShelfClip
    }

    fn start(&self) {
        if self.running.swap(true, Ordering::AcqRel) {
            return;
        }
        let current_seq = self.clipboard.sequence_number();
        {
            let mut inner = self.lock_inner();
            // Trigger one immediate capture pass on startup when clipboard recording is enabled
            // so existing non-sensitive clipboard contents are captured; SHA-256 deduplication
            // prevents duplicate entries if already persisted.
            inner.last_clip_seq = if inner.store.clipboard_enabled() {
                current_seq.wrapping_sub(1)
            } else {
                current_seq
            };
        }

        let inner = Arc::clone(&self.inner);
        let clipboard = Arc::clone(&self.clipboard);
        let on_change = Arc::clone(&self.on_change);
        let running = Arc::clone(&self.running);
        let wake_mu = Arc::clone(&self.wake_mu);
        let wake_cv = Arc::clone(&self.wake_cv);
        let interval = self.poll_interval;

        let spawned = thread::Builder::new()
            .name("nanoisland-shelf-clip".to_owned())
            .spawn(move || {
                while running.load(Ordering::Acquire) {
                    let enabled = inner
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .store
                        .clipboard_enabled();
                    if !enabled {
                        // Zero-wakeup sleep while clipboard recording is paused.
                        let guard = wake_mu.lock().unwrap_or_else(PoisonError::into_inner);
                        if !running.load(Ordering::Acquire) {
                            break;
                        }
                        drop(wake_cv.wait(guard));
                        continue;
                    }
                    let _ = poll_clipboard_step(&inner, &clipboard, &on_change);
                    let guard = wake_mu.lock().unwrap_or_else(PoisonError::into_inner);
                    if !running.load(Ordering::Acquire) {
                        break;
                    }
                    drop(wake_cv.wait_timeout(guard, interval));
                }
            });

        match spawned {
            Ok(join_handle) => {
                let mut slot = self.worker.lock().unwrap_or_else(PoisonError::into_inner);
                *slot = Some(join_handle);
            }
            Err(err) => {
                self.running.store(false, Ordering::Release);
                let mut inner = self.lock_inner();
                inner.healthy = false;
                inner.status_message = format!("failed to spawn clipboard watcher: {err}");
            }
        }
    }

    fn stop(&self) {
        self.running.store(false, Ordering::Release);
        self.wake_cv.notify_all();
        let maybe_handle = {
            let mut slot = self.worker.lock().unwrap_or_else(PoisonError::into_inner);
            slot.take()
        };
        if let Some(join_handle) = maybe_handle {
            let _ = join_handle.join();
        }
    }

    fn status(&self) -> IslandServiceStatus {
        let inner = self.lock_inner();
        IslandServiceStatus {
            running: self.running.load(Ordering::Acquire),
            healthy: inner.healthy,
            message: inner.status_message.clone(),
        }
    }

    fn handle_action(&self, action: &IslandAction) -> bool {
        let IslandAction::Shelf(shelf_action) = action else {
            return false;
        };
        self.handle_shelf_action(shelf_action);
        true
    }
}

impl Drop for ShelfService {
    fn drop(&mut self) {
        self.stop();
    }
}

fn persist_locked(inner: &mut ShelfServiceInner) -> Result<(), String> {
    let Some(path) = inner.storage_path.clone() else {
        return Ok(());
    };
    let result = inner.store.save_to_file(&path);
    gc_orphan_clipboard_thumbs(Some(&path), &inner.store);
    match result {
        Ok(()) => {
            inner.healthy = true;
            inner.status_message = "persisted".to_owned();
            Ok(())
        }
        Err(err) => {
            inner.healthy = false;
            inner.status_message = err.clone();
            Err(err)
        }
    }
}

/// Removes unreferenced `clip_*.bmp` / `clip_*.png` files inside `clipboard_thumbs/` so evicted
/// or deleted clipboard screenshots never leak unbounded disk space.
fn gc_orphan_clipboard_thumbs(storage_path: Option<&Path>, store: &ShelfStore) {
    let dir = storage_path
        .and_then(Path::parent)
        .filter(|p| !p.as_os_str().is_empty())
        .map(|parent| parent.join("clipboard_thumbs"))
        .unwrap_or_else(default_clipboard_thumbs_dir);
    let Ok(entries) = fs::read_dir(&dir) else {
        return;
    };
    let referenced: HashSet<String> = store
        .clipboard_items()
        .into_iter()
        .filter(|it| it.kind == ClipboardKind::ImageThumb)
        .filter_map(|it| {
            Path::new(&it.payload)
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_ascii_lowercase)
        })
        .collect();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        let is_managed_thumb = lower.starts_with("clip_")
            && (lower.ends_with(".bmp") || lower.ends_with(".png"));
        if is_managed_thumb && !referenced.contains(&lower) {
            let _ = fs::remove_file(&path);
        }
    }
}

fn notify_on_change(on_change: &Arc<RwLock<Option<ChangeCallback>>>) {
    let cb = on_change
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .map(Arc::clone);
    if let Some(callback) = cb {
        callback();
    }
}

fn save_clipboard_bmp_thumb(
    storage_path: Option<&Path>,
    bmp_bytes: &[u8],
) -> Result<PathBuf, String> {
    let dir = storage_path
        .and_then(Path::parent)
        .filter(|p| !p.as_os_str().is_empty())
        .map(|parent| parent.join("clipboard_thumbs"))
        .unwrap_or_else(default_clipboard_thumbs_dir);
    fs::create_dir_all(&dir)
        .map_err(|e| format!("failed to create clipboard thumbs dir {}: {e}", dir.display()))?;
    let hash = bytes_sha256_hex(bmp_bytes);
    let path = dir.join(format!("clip_{}.bmp", &hash[..32]));
    if !path.exists() {
        let tmp_path = dir.join(format!("clip_{}.{}.tmp", &hash[..16], std::process::id()));
        if let Err(err) = fs::write(&tmp_path, bmp_bytes) {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("failed to write temp clipboard bmp {}: {err}", tmp_path.display()));
        }
        if let Err(err) = fs::rename(&tmp_path, &path) {
            let _ = fs::remove_file(&tmp_path);
            if !path.exists() {
                return Err(format!("failed to commit clipboard bmp {}: {err}", path.display()));
            }
        }
    }
    Ok(path)
}

fn poll_clipboard_step(
    inner: &Arc<Mutex<ShelfServiceInner>>,
    clipboard: &Arc<dyn ClipboardBackend>,
    on_change: &Arc<RwLock<Option<ChangeCallback>>>,
) -> bool {
    poll_clipboard_impl(inner, clipboard, on_change, false)
}

fn poll_clipboard_impl(
    inner: &Arc<Mutex<ShelfServiceInner>>,
    clipboard: &Arc<dyn ClipboardBackend>,
    on_change: &Arc<RwLock<Option<ChangeCallback>>>,
    force: bool,
) -> bool {
    let seq = clipboard.sequence_number();
    let storage_path = {
        let mut state = inner.lock().unwrap_or_else(PoisonError::into_inner);
        if !state.store.clipboard_enabled() {
            state.last_clip_seq = seq;
            return false;
        }
        if !force && seq == state.last_clip_seq {
            return false;
        }
        state.storage_path.clone()
    };

    let recorded = match clipboard.read_text() {
        ClipboardReadOutcome::Text { text, source_app } => {
            let mut state = inner.lock().unwrap_or_else(PoisonError::into_inner);
            state.last_clip_seq = seq;
            if state
                .store
                .record_clipboard_text(&text, &source_app)
                .is_some()
            {
                let _ = persist_locked(&mut state);
                true
            } else {
                false
            }
        }
        ClipboardReadOutcome::Image {
            bmp_bytes,
            width,
            height,
            source_app,
        } => match save_clipboard_bmp_thumb(storage_path.as_deref(), &bmp_bytes) {
            Ok(thumb_path) => {
                let path_str = thumb_path.to_string_lossy().into_owned();
                let caption = format!("{width}×{height} BMP");
                let mut state = inner.lock().unwrap_or_else(PoisonError::into_inner);
                state.last_clip_seq = seq;
                if state
                    .store
                    .record_clipboard_image(&path_str, &caption, &source_app)
                    .is_some()
                {
                    let _ = persist_locked(&mut state);
                    true
                } else {
                    false
                }
            }
            Err(err) => {
                let mut state = inner.lock().unwrap_or_else(PoisonError::into_inner);
                state.last_clip_seq = seq;
                state.status_message = err;
                false
            }
        },
        ClipboardReadOutcome::Files { paths, source_app } => {
            let mut state = inner.lock().unwrap_or_else(PoisonError::into_inner);
            state.last_clip_seq = seq;
            if state
                .store
                .record_clipboard_files(&paths, &source_app)
                .is_some()
            {
                let _ = persist_locked(&mut state);
                true
            } else {
                false
            }
        }
        ClipboardReadOutcome::SensitiveSkipped | ClipboardReadOutcome::EmptyOrUnsupported => {
            let mut state = inner.lock().unwrap_or_else(PoisonError::into_inner);
            state.last_clip_seq = seq;
            false
        }
        ClipboardReadOutcome::Busy => false,
    };

    if recorded {
        notify_on_change(on_change);
    }
    recorded
}

fn is_windows_absolute_path(line: &str) -> bool {
    let bytes = line.as_bytes();
    (bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/'))
        || line.starts_with("\\\\")
}

fn extract_existing_file_paths(payload: &str) -> Option<Vec<String>> {
    let lines: Vec<String> = payload
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .collect();
    if lines.is_empty() {
        return None;
    }
    if lines
        .iter()
        .all(|p| is_windows_absolute_path(p) && Path::new(p).exists())
    {
        Some(lines)
    } else {
        None
    }
}
