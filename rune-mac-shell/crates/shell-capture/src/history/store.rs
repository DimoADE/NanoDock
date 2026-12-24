use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Cursor, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::annotate::composite_annotations;
use crate::model::{
    AnnotationItem, HistoryEntryMeta, HistoryMediaKind, HistoryRecord, RgbaBuffer,
};

/// Maximum number of screenshot history entries retained in the ring store.
pub const MAX_HISTORY_ENTRIES: usize = 20;

const THUMB_MAX_EDGE: u32 = 240;
const INDEX_FILE_NAME: &str = "index.json";

static ID_SEQ: AtomicU64 = AtomicU64::new(1);

fn store_dir_lock(root_dir: &Path) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();
    let key = root_dir.to_string_lossy().to_ascii_lowercase();
    let map = LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
    Arc::clone(guard.entry(key).or_insert_with(|| Arc::new(Mutex::new(()))))
}

/// Disk-backed ring store persisting lossless original PNGs, non-destructive vector annotation
/// JSON, and low-memory thumbnails (longest edge <= 240 px).
#[derive(Debug, Clone)]
pub struct ShotHistoryStore {
    root_dir: PathBuf,
    max_entries: usize,
}

impl ShotHistoryStore {
    /// Creates a store rooted at `%LOCALAPPDATA%\rune-mac-shell\shot-history`.
    #[must_use]
    pub fn default_store() -> Self {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        Self {
            root_dir: base.join("rune-mac-shell").join("shot-history"),
            max_entries: MAX_HISTORY_ENTRIES,
        }
    }

    /// Creates a store rooted at a caller-supplied directory (ideal for isolated tests).
    #[must_use]
    pub fn with_dir(root_dir: PathBuf) -> Self {
        Self {
            root_dir,
            max_entries: MAX_HISTORY_ENTRIES,
        }
    }

    /// Creates a store rooted at `root_dir` with a custom ring capacity.
    #[must_use]
    pub fn with_dir_and_limit(root_dir: PathBuf, max_entries: usize) -> Self {
        Self {
            root_dir,
            max_entries: max_entries.max(1),
        }
    }

    #[must_use]
    pub fn root_dir(&self) -> &Path {
        &self.root_dir
    }

    /// Saves a screenshot's raw base image, vector annotation nodes, and a <=240px thumbnail.
    /// Automatically evicts the oldest entries once `max_entries` is exceeded.
    pub fn save_entry(
        &self,
        base_image: &RgbaBuffer,
        annotations: &[AnnotationItem],
    ) -> Result<HistoryEntryMeta, String> {
        self.save_entry_with_meta(base_image, annotations, None, None)
    }

    /// Saves a screenshot or derived annotated image along with optional source application name
    /// and parent capture ID. When annotations are non-empty, the thumbnail renders the composited
    /// annotated image while preserving the lossless base PNG and vector annotations for re-editing.
    pub fn save_entry_with_meta(
        &self,
        base_image: &RgbaBuffer,
        annotations: &[AnnotationItem],
        source_app: Option<&str>,
        parent_id: Option<&str>,
    ) -> Result<HistoryEntryMeta, String> {
        if base_image.is_empty() {
            return Err("cannot save empty image to history".to_string());
        }
        let dir_lock = store_dir_lock(&self.root_dir);
        let _dir_guard = dir_lock.lock().unwrap_or_else(|e| e.into_inner());
        fs::create_dir_all(&self.root_dir)
            .map_err(|e| format!("failed to create history dir: {e}"))?;

        let now_ms = current_unix_ms();
        let seq = ID_SEQ.fetch_add(1, Ordering::Relaxed);
        let id = format!("shot_{now_ms}_{seq}");

        let image_file = format!("{id}.png");
        let annotations_file = format!("{id}.ann.json");
        let thumb_file = format!("{id}.thumb.png");

        let thumb = if annotations.is_empty() {
            downscale_thumbnail(base_image, THUMB_MAX_EDGE)
        } else {
            let composited = composite_annotations(base_image, annotations);
            downscale_thumbnail(&composited, THUMB_MAX_EDGE)
        };

        write_png_file(&self.root_dir.join(&image_file), base_image)?;
        write_png_file(&self.root_dir.join(&thumb_file), &thumb)?;
        let ann_json = serde_json::to_vec_pretty(annotations)
            .map_err(|e| format!("failed to serialize annotations: {e}"))?;
        atomic_write(&self.root_dir.join(&annotations_file), &ann_json)?;

        let clean_app = source_app.map(str::trim).unwrap_or("").to_owned();
        let clean_parent = parent_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);

        let meta = HistoryEntryMeta {
            id,
            created_unix_ms: now_ms,
            width: base_image.width,
            height: base_image.height,
            annotation_count: annotations.len(),
            image_file,
            annotations_file,
            thumb_file,
            source_app: clean_app,
            parent_id: clean_parent,
            media_kind: HistoryMediaKind::Image,
            media_path: None,
            duration_secs: 0.0,
        };

        let mut index = self.read_index_checked()?;
        index.insert(0, meta.clone());
        self.evict_excess_entries(&mut index);
        self.write_index(&index)?;
        Ok(meta)
    }

    /// Saves a region screen recording (MP4 or GIF) reference into the history ring store.
    ///
    /// Only a lightweight `<= 240px` preview thumbnail (`{id}.thumb.png`) is written inside
    /// `shot-history`; the external recording file at `media_path` is referenced by path and is
    /// never duplicated or deleted during history eviction or removal.
    #[allow(clippy::too_many_arguments)]
    pub fn save_recording_entry(
        &self,
        preview_frame: &RgbaBuffer,
        media_path: &Path,
        is_gif: bool,
        width: u32,
        height: u32,
        duration_secs: f32,
        source_app: Option<&str>,
    ) -> Result<HistoryEntryMeta, String> {
        if preview_frame.is_empty() {
            return Err("cannot save recording history with empty preview frame".to_string());
        }
        let path_str = media_path.to_string_lossy().trim().to_owned();
        if path_str.is_empty() {
            return Err("cannot save recording history with empty media path".to_string());
        }
        let dir_lock = store_dir_lock(&self.root_dir);
        let _dir_guard = dir_lock.lock().unwrap_or_else(|e| e.into_inner());
        fs::create_dir_all(&self.root_dir)
            .map_err(|e| format!("failed to create history dir: {e}"))?;

        let now_ms = current_unix_ms();
        let seq = ID_SEQ.fetch_add(1, Ordering::Relaxed);
        let id = format!("rec_{now_ms}_{seq}");
        let thumb_file = format!("{id}.thumb.png");

        let thumb = downscale_thumbnail(preview_frame, THUMB_MAX_EDGE);
        write_png_file(&self.root_dir.join(&thumb_file), &thumb)?;

        let clean_app = source_app.map(str::trim).unwrap_or("").to_owned();
        let meta = HistoryEntryMeta {
            id,
            created_unix_ms: now_ms,
            width: width.max(1),
            height: height.max(1),
            annotation_count: 0,
            image_file: String::new(),
            annotations_file: String::new(),
            thumb_file,
            source_app: clean_app,
            parent_id: None,
            media_kind: if is_gif {
                HistoryMediaKind::Gif
            } else {
                HistoryMediaKind::Video
            },
            media_path: Some(path_str),
            duration_secs: duration_secs.max(0.0),
        };

        let mut index = self.read_index_checked()?;
        index.insert(0, meta.clone());
        self.evict_excess_entries(&mut index);
        self.write_index(&index)?;
        Ok(meta)
    }

    fn evict_excess_entries(&self, index: &mut Vec<HistoryEntryMeta>) {
        // Enforce ring capacity on root (non-derived) captures and cascade-evict their children.
        loop {
            let root_count = index.iter().filter(|m| m.parent_id.is_none()).count();
            if root_count <= self.max_entries {
                break;
            }
            let Some(oldest_root_pos) = index.iter().rposition(|m| m.parent_id.is_none()) else {
                break;
            };
            let evicted_root = index.remove(oldest_root_pos);
            let evicted_id = evicted_root.id.clone();
            self.remove_entry_files(&evicted_root);
            index.retain(|entry| {
                if entry.parent_id.as_deref() == Some(evicted_id.as_str()) {
                    self.remove_entry_files(entry);
                    false
                } else {
                    true
                }
            });
        }

        // Also cap total derived entries so disk usage stays bounded.
        let total_cap = self.max_entries.saturating_mul(4).max(self.max_entries);
        while index.len() > total_cap {
            if let Some(oldest_child_pos) = index.iter().rposition(|m| m.parent_id.is_some()) {
                let evicted = index.remove(oldest_child_pos);
                self.remove_entry_files(&evicted);
            } else if let Some(evicted) = index.pop() {
                self.remove_entry_files(&evicted);
            }
        }
    }

    /// Looks up persisted metadata for a single history entry without loading pixel buffers.
    #[must_use]
    pub fn load_entry_meta(&self, id: &str) -> Option<HistoryEntryMeta> {
        self.read_index().into_iter().find(|m| m.id == id)
    }

    /// Updates persisted vector annotations for an existing history entry after re-editing
    /// and refreshes its cached thumbnail.
    pub fn update_annotations(
        &self,
        id: &str,
        annotations: &[AnnotationItem],
    ) -> Result<(), String> {
        let dir_lock = store_dir_lock(&self.root_dir);
        let _dir_guard = dir_lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut index = self.read_index_checked()?;
        let Some(meta) = index.iter_mut().find(|m| m.id == id) else {
            return Err(format!("history entry `{id}` not found"));
        };
        let ann_json = serde_json::to_vec_pretty(annotations)
            .map_err(|e| format!("failed to serialize annotations: {e}"))?;
        atomic_write(&self.root_dir.join(&meta.annotations_file), &ann_json)?;
        if let Ok(base) = read_png_file(&self.root_dir.join(&meta.image_file)) {
            let thumb = if annotations.is_empty() {
                downscale_thumbnail(&base, THUMB_MAX_EDGE)
            } else {
                let composited = composite_annotations(&base, annotations);
                downscale_thumbnail(&composited, THUMB_MAX_EDGE)
            };
            let _ = write_png_file(&self.root_dir.join(&meta.thumb_file), &thumb);
        }
        meta.annotation_count = annotations.len();
        self.write_index(&index)
    }

    /// Lists history records in reverse chronological order with thumbnails and annotations only
    /// (full-resolution PNGs are NOT loaded into memory).
    #[must_use]
    pub fn list_entries(&self) -> Vec<HistoryRecord> {
        let index = self.read_index();
        index
            .into_iter()
            .map(|meta| {
                let annotations = if meta.annotations_file.is_empty() {
                    Vec::new()
                } else {
                    self.read_annotations_file(&meta.annotations_file)
                };
                let thumbnail = if meta.thumb_file.is_empty() {
                    None
                } else {
                    read_png_file(&self.root_dir.join(&meta.thumb_file)).ok()
                };
                HistoryRecord {
                    meta,
                    annotations,
                    thumbnail,
                }
            })
            .collect()
    }

    /// Loads the full-resolution lossless base image and vector annotations for re-editing.
    pub fn load_full_image(&self, id: &str) -> Result<(RgbaBuffer, Vec<AnnotationItem>), String> {
        let index = self.read_index();
        let Some(meta) = index.into_iter().find(|m| m.id == id) else {
            return Err(format!("history entry `{id}` not found"));
        };
        if meta.is_recording() || meta.image_file.is_empty() {
            return Err(format!("history entry `{id}` is a recording, not an image"));
        }
        let image = read_png_file(&self.root_dir.join(&meta.image_file))?;
        let annotations = if meta.annotations_file.is_empty() {
            Vec::new()
        } else {
            self.read_annotations_file(&meta.annotations_file)
        };
        Ok((image, annotations))
    }

    /// Deletes a single history entry (and any derived annotated children) from disk.
    pub fn delete_entry(&self, id: &str) -> Result<(), String> {
        self.delete_entry_with_children(id, true)
    }

    /// Deletes a history entry. When `cascade_children` is `true`, derived annotated images
    /// pointing to `id` are also deleted; when `false`, derived images are promoted to standalone
    /// top-level entries so flat-mode deletion never silently removes another visible row.
    ///
    /// Entries whose underlying files could not be deleted remain recorded in `index.json`.
    pub fn delete_entry_with_children(&self, id: &str, cascade_children: bool) -> Result<(), String> {
        let dir_lock = store_dir_lock(&self.root_dir);
        let _dir_guard = dir_lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut index = self.read_index_checked()?;
        let Some(pos) = index.iter().position(|m| m.id == id) else {
            return Ok(());
        };
        let mut failures = Vec::new();
        let target_errs = self.remove_entry_files_checked(&index[pos]);
        if target_errs.is_empty() {
            index.remove(pos);
        } else {
            failures.extend(target_errs);
        }
        if cascade_children {
            index.retain(|entry| {
                if entry.parent_id.as_deref() == Some(id) {
                    let errs = self.remove_entry_files_checked(entry);
                    if errs.is_empty() {
                        false
                    } else {
                        failures.extend(errs);
                        true
                    }
                } else {
                    true
                }
            });
        } else {
            for entry in &mut index {
                if entry.parent_id.as_deref() == Some(id) {
                    entry.parent_id = None;
                }
            }
        }
        self.write_index(&index)?;
        if !failures.is_empty() {
            return Err(format!(
                "failed to remove {} file(s): {}",
                failures.len(),
                failures.join("; ")
            ));
        }
        Ok(())
    }

    /// Deletes all history entries and resets the persisted index.
    ///
    /// If the persisted index is unreadable or corrupted, preserves the original index and files
    /// on disk and returns `Err`. Any entry whose files fail to delete (e.g. locked by another
    /// process) is retained in `index.json` so on-disk state, index, and UI stay consistent.
    pub fn clear_all(&self) -> Result<(), String> {
        let dir_lock = store_dir_lock(&self.root_dir);
        let _dir_guard = dir_lock.lock().unwrap_or_else(|e| e.into_inner());
        let index = self.read_index_checked()?;
        let mut retained = Vec::new();
        let mut failures = Vec::new();
        let mut kept_files = HashSet::new();

        for entry in index {
            let errs = self.remove_entry_files_checked(&entry);
            if errs.is_empty() {
                continue;
            }
            failures.extend(errs);
            kept_files.insert(entry.image_file.to_ascii_lowercase());
            kept_files.insert(entry.annotations_file.to_ascii_lowercase());
            kept_files.insert(entry.thumb_file.to_ascii_lowercase());
            retained.push(entry);
        }

        // Sweep any orphan screenshot artifacts left in `root_dir` that are not referenced by a
        // retained entry.
        if self.root_dir.exists() {
            match fs::read_dir(&self.root_dir) {
                Ok(dir_entries) => {
                    for dir_entry in dir_entries.flatten() {
                        let path = dir_entry.path();
                        if !path.is_file() {
                            continue;
                        }
                        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                            continue;
                        };
                        let lower = name.to_ascii_lowercase();
                        if lower == INDEX_FILE_NAME || kept_files.contains(&lower) {
                            continue;
                        }
                        let is_shot_artifact = ((lower.starts_with("shot_")
                            || lower.starts_with("rec_"))
                            && (lower.ends_with(".png") || lower.ends_with(".ann.json")))
                            || lower.ends_with(".tmp");
                        if !is_shot_artifact {
                            continue;
                        }
                        if let Err(err) = fs::remove_file(&path)
                            && err.kind() != ErrorKind::NotFound
                        {
                            failures.push(format!("`{name}`: {err}"));
                        }
                    }
                }
                Err(err) => failures.push(format!("read history dir: {err}")),
            }
            self.write_index(&retained)?;
        }

        if !failures.is_empty() {
            return Err(format!(
                "failed to remove {} screenshot file(s); {} entr(y/ies) retained: {}",
                failures.len(),
                retained.len(),
                failures.join("; ")
            ));
        }
        Ok(())
    }

    fn read_index(&self) -> Vec<HistoryEntryMeta> {
        self.read_index_checked().unwrap_or_default()
    }

    fn read_index_checked(&self) -> Result<Vec<HistoryEntryMeta>, String> {
        let path = self.root_dir.join(INDEX_FILE_NAME);
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => {
                return Err(format!(
                    "failed to read screenshot history index `{}`: {err}",
                    path.display()
                ));
            }
        };
        serde_json::from_slice(&bytes).map_err(|err| {
            format!(
                "corrupt screenshot history index `{}` preserved on disk: {err}",
                path.display()
            )
        })
    }

    fn write_index(&self, entries: &[HistoryEntryMeta]) -> Result<(), String> {
        fs::create_dir_all(&self.root_dir)
            .map_err(|e| format!("failed to create history dir: {e}"))?;
        let data = serde_json::to_vec_pretty(entries)
            .map_err(|e| format!("failed to serialize history index: {e}"))?;
        atomic_write(&self.root_dir.join(INDEX_FILE_NAME), &data)
    }

    fn read_annotations_file(&self, file_name: &str) -> Vec<AnnotationItem> {
        let Ok(bytes) = fs::read(self.root_dir.join(file_name)) else {
            return Vec::new();
        };
        serde_json::from_slice(&bytes).unwrap_or_default()
    }

    fn remove_entry_files(&self, meta: &HistoryEntryMeta) {
        let _ = self.remove_entry_files_checked(meta);
    }

    fn remove_entry_files_checked(&self, meta: &HistoryEntryMeta) -> Vec<String> {
        let mut errors = Vec::new();
        for rel in [&meta.image_file, &meta.annotations_file, &meta.thumb_file] {
            if rel.is_empty() {
                continue;
            }
            let path = self.root_dir.join(rel);
            if let Err(err) = fs::remove_file(&path)
                && err.kind() != ErrorKind::NotFound
            {
                errors.push(format!("`{rel}`: {err}"));
            }
        }
        errors
    }
}

fn current_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn atomic_write(dest: &Path, data: &[u8]) -> Result<(), String> {
    let seq = ID_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(
        "{}.{}.tmp",
        dest.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("history"),
        seq
    );
    let tmp_path = dest.with_file_name(tmp_name);
    fs::write(&tmp_path, data).map_err(|e| format!("failed to write temp file: {e}"))?;

    if fs::rename(&tmp_path, dest).is_err() {
        let _ = fs::remove_file(dest);
        fs::rename(&tmp_path, dest).map_err(|e| {
            let _ = fs::remove_file(&tmp_path);
            format!("failed to replace `{}`: {e}", dest.display())
        })?;
    }
    Ok(())
}

fn downscale_thumbnail(src: &RgbaBuffer, max_edge: u32) -> RgbaBuffer {
    if src.width <= max_edge && src.height <= max_edge {
        return src.clone();
    }
    let scale = (max_edge as f32) / (src.width.max(src.height) as f32);
    let tw = ((src.width as f32) * scale).round().max(1.0) as u32;
    let th = ((src.height as f32) * scale).round().max(1.0) as u32;

    let src_w = src.width as usize;
    let src_h = src.height as usize;
    let dst_w = tw as usize;
    let dst_h = th as usize;
    let mut pixels = vec![0u8; dst_w * dst_h * 4];
    let (src_px, _) = src.pixels.as_chunks::<4>();
    let (dst_px, _) = pixels.as_chunks_mut::<4>();

    if src_px.len() < src_w.saturating_mul(src_h) {
        return RgbaBuffer {
            width: tw,
            height: th,
            pixels,
        };
    }

    let mut x_ranges = Vec::with_capacity(dst_w);
    for tx in 0..tw {
        let sx0 = ((u64::from(tx) * u64::from(src.width)) / u64::from(tw)) as usize;
        let sx1 = (((u64::from(tx + 1) * u64::from(src.width)) / u64::from(tw)) as usize)
            .max(sx0 + 1)
            .min(src_w);
        x_ranges.push((sx0, sx1));
    }

    for ty in 0..th {
        let sy0 = ((u64::from(ty) * u64::from(src.height)) / u64::from(th)) as usize;
        let sy1 = (((u64::from(ty + 1) * u64::from(src.height)) / u64::from(th)) as usize)
            .max(sy0 + 1)
            .min(src_h);
        let dst_row = &mut dst_px[(ty as usize) * dst_w..(ty as usize + 1) * dst_w];

        for (tx, &(sx0, sx1)) in x_ranges.iter().enumerate() {
            let mut sum_r = 0u64;
            let mut sum_g = 0u64;
            let mut sum_b = 0u64;
            let mut sum_a = 0u64;
            for sy in sy0..sy1 {
                let row_slice = &src_px[sy * src_w + sx0..sy * src_w + sx1];
                for &[r, g, b, a] in row_slice {
                    sum_r += u64::from(r);
                    sum_g += u64::from(g);
                    sum_b += u64::from(b);
                    sum_a += u64::from(a);
                }
            }
            let count = ((sy1 - sy0) as u64) * ((sx1 - sx0) as u64);
            dst_row[tx] = [
                (sum_r / count) as u8,
                (sum_g / count) as u8,
                (sum_b / count) as u8,
                (sum_a / count) as u8,
            ];
        }
    }

    RgbaBuffer {
        width: tw,
        height: th,
        pixels,
    }
}

fn write_png_file(path: &Path, image: &RgbaBuffer) -> Result<(), String> {
    let encoded = crate::export::file_export::encode_png_fast(image)?;
    atomic_write(path, &encoded)
}

fn read_png_file(path: &Path) -> Result<RgbaBuffer, String> {
    let bytes =
        fs::read(path).map_err(|e| format!("failed to read PNG `{}`: {e}", path.display()))?;
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("PNG decode header error: {e}"))?;
    let buf_size = reader
        .output_buffer_size()
        .ok_or_else(|| "PNG output buffer size unavailable".to_string())?;
    let mut raw = vec![0u8; buf_size];
    let info = reader
        .next_frame(&mut raw)
        .map_err(|e| format!("PNG decode frame error: {e}"))?;
    let frame = &raw[..info.buffer_size()];

    let pixels = match info.color_type {
        png::ColorType::Rgba => frame.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((info.width as usize) * (info.height as usize) * 4);
            for px in frame.as_chunks::<3>().0 {
                out.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity((info.width as usize) * (info.height as usize) * 4);
            for px in frame.as_chunks::<2>().0 {
                out.extend_from_slice(&[px[0], px[0], px[0], px[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity((info.width as usize) * (info.height as usize) * 4);
            for &g in frame {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        other => return Err(format!("unsupported decoded PNG color type: {other:?}")),
    };

    RgbaBuffer::from_raw(info.width, info.height, pixels)
        .ok_or_else(|| "decoded PNG pixel buffer size mismatch".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn naive_downscale_thumbnail(src: &RgbaBuffer, max_edge: u32) -> RgbaBuffer {
        if src.width <= max_edge && src.height <= max_edge {
            return src.clone();
        }
        let scale = (max_edge as f32) / (src.width.max(src.height) as f32);
        let tw = ((src.width as f32) * scale).round().max(1.0) as u32;
        let th = ((src.height as f32) * scale).round().max(1.0) as u32;
        let mut pixels = vec![0u8; (tw as usize) * (th as usize) * 4];
        for ty in 0..th {
            let sy0 = ((u64::from(ty) * u64::from(src.height)) / u64::from(th)) as u32;
            let sy1 = (((u64::from(ty + 1) * u64::from(src.height)) / u64::from(th)) as u32)
                .max(sy0 + 1)
                .min(src.height);
            for tx in 0..tw {
                let sx0 = ((u64::from(tx) * u64::from(src.width)) / u64::from(tw)) as u32;
                let sx1 = (((u64::from(tx + 1) * u64::from(src.width)) / u64::from(tw)) as u32)
                    .max(sx0 + 1)
                    .min(src.width);
                let mut sum = [0u64; 4];
                let mut count = 0u64;
                for sy in sy0..sy1 {
                    for sx in sx0..sx1 {
                        if let Some(px) = src.pixel_at(sx, sy) {
                            for c in 0..4 {
                                sum[c] += u64::from(px[c]);
                            }
                            count += 1;
                        }
                    }
                }
                let off = ((ty as usize) * (tw as usize) + (tx as usize)) * 4;
                for c in 0..4 {
                    pixels[off + c] = (sum[c] / count) as u8;
                }
            }
        }
        RgbaBuffer {
            width: tw,
            height: th,
            pixels,
        }
    }

    #[test]
    fn row_sliced_downscale_thumbnail_matches_naive_reference() {
        let mut src = RgbaBuffer::new_filled(513, 337, [0, 0, 0, 255]);
        for y in 0..src.height {
            for x in 0..src.width {
                src.set_pixel(
                    x,
                    y,
                    [
                        ((x * 7 + y) % 256) as u8,
                        ((y * 11 + x) % 256) as u8,
                        ((x ^ y) % 256) as u8,
                        255,
                    ],
                );
            }
        }
        assert_eq!(
            downscale_thumbnail(&src, 240),
            naive_downscale_thumbnail(&src, 240)
        );
    }

    #[test]
    fn recording_history_persists_thumbnail_preserves_video_file_on_eviction_and_keeps_legacy_index_compat()
    {
        let seq = ID_SEQ.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "nanoshot-rec-history-test-{}-{seq}",
            std::process::id()
        ));
        let hist_dir = root.join("history");
        let videos_dir = root.join("videos");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&videos_dir).expect("create videos dir");

        let mp4_path = videos_dir.join("NanoShot_Record_1.mp4");
        let gif_path = videos_dir.join("NanoShot_Record_2.gif");
        fs::write(&mp4_path, b"fake-mp4-bytes").expect("write mp4");
        fs::write(&gif_path, b"fake-gif-bytes").expect("write gif");

        // 1. Legacy index.json without media_kind / media_path / duration_secs deserializes cleanly.
        let legacy_json = r#"[{
            "id": "shot_100_1",
            "created_unix_ms": 1700000000000,
            "width": 800,
            "height": 600,
            "annotation_count": 0,
            "image_file": "shot_100_1.png",
            "annotations_file": "shot_100_1.ann.json",
            "thumb_file": "shot_100_1.thumb.png"
        }]"#;
        fs::create_dir_all(&hist_dir).expect("create hist dir");
        fs::write(hist_dir.join(INDEX_FILE_NAME), legacy_json).expect("write legacy index");

        let store = ShotHistoryStore::with_dir_and_limit(hist_dir.clone(), 2);
        let legacy_entries = store.list_entries();
        assert_eq!(legacy_entries.len(), 1);
        assert_eq!(legacy_entries[0].meta.media_kind, HistoryMediaKind::Image);
        assert_eq!(legacy_entries[0].meta.media_path, None);
        assert_eq!(legacy_entries[0].meta.duration_secs, 0.0);

        // 2. Save MP4 and GIF recording entries: thumbnails stored, videos NOT copied into hist_dir.
        let frame = RgbaBuffer::new_filled(320, 180, [40, 120, 240, 255]);
        let mp4_meta = store
            .save_recording_entry(&frame, &mp4_path, false, 1280, 720, 12.4, None)
            .expect("save mp4 recording");
        assert_eq!(mp4_meta.media_kind, HistoryMediaKind::Video);
        assert_eq!(
            mp4_meta.media_path.as_deref(),
            Some(mp4_path.to_string_lossy().as_ref())
        );
        assert!((mp4_meta.duration_secs - 12.4).abs() < 0.01);
        assert!(hist_dir.join(&mp4_meta.thumb_file).is_file());
        assert!(mp4_meta.image_file.is_empty());

        let gif_meta = store
            .save_recording_entry(&frame, &gif_path, true, 640, 360, 4.8, Some("Browser"))
            .expect("save gif recording");
        assert_eq!(gif_meta.media_kind, HistoryMediaKind::Gif);
        assert_eq!(store.list_entries().len(), 2);

        // 3. Evicting oldest recording removes its thumbnail but NEVER deletes user's MP4 file.
        let img = RgbaBuffer::new_filled(64, 64, [255, 0, 0, 255]);
        let _ = store.save_entry(&img, &[]).expect("save screenshot to trigger eviction");
        assert!(!hist_dir.join(&mp4_meta.thumb_file).exists());
        assert!(mp4_path.is_file(), "eviction must NOT delete external MP4 file");

        // 4. Explicit delete_entry and clear_all also preserve user's GIF file.
        store.delete_entry(&gif_meta.id).expect("delete gif entry");
        assert!(!hist_dir.join(&gif_meta.thumb_file).exists());
        assert!(gif_path.is_file(), "delete_entry must NOT delete external GIF file");
        store.clear_all().expect("clear all");
        assert!(gif_path.is_file(), "clear_all must NOT delete external GIF file");

        let _ = fs::remove_dir_all(&root);
    }
}
