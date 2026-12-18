//! Persistent 10-entry color picker history and compressed PNG closed-pin recovery archive
//! ported from RustPin (`color_history` & `pin.rs` recovery stack).

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::export::encode_image;
use crate::model::{AnnotationItem, ExportFormat, RgbaBuffer};

pub const MAX_COLOR_HISTORY: usize = 10;
pub const MAX_PIN_ARCHIVE: usize = 12;
/// Total compressed-PNG byte budget for the closed-pin recovery stack (16 MiB) so a dozen
/// full-resolution 4K captures cannot pin ~100 MB of RAM indefinitely.
pub const MAX_PIN_ARCHIVE_BYTES: usize = 16 * 1024 * 1024;

/// Single persisted eyedropper color entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColorHistoryEntry {
    pub hex: String,
    pub rgb: String,
    pub rgba: [u8; 4],
}

/// Persistent ring buffer for the 10 most recent picked colors.
pub struct ColorHistoryStore {
    path: PathBuf,
}

impl ColorHistoryStore {
    #[must_use]
    pub fn default_store() -> Self {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("NanoDock")
            .join("NanoShot");
        Self {
            path: base.join("color_history.json"),
        }
    }

    #[must_use]
    pub fn with_path(path: PathBuf) -> Self {
        Self { path }
    }

    #[must_use]
    pub fn list(&self) -> Vec<ColorHistoryEntry> {
        fs::read_to_string(&self.path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Vec<ColorHistoryEntry>>(&raw).ok())
            .unwrap_or_default()
    }

    /// Records `rgba` at the front (deduplicated by HEX), capping at 10 entries.
    pub fn push(&self, rgba: [u8; 4]) -> Vec<ColorHistoryEntry> {
        let hex = format!("#{:02X}{:02X}{:02X}", rgba[0], rgba[1], rgba[2]);
        let rgb = format!("RGB({}, {}, {})", rgba[0], rgba[1], rgba[2]);
        let mut items = self.list();
        items.retain(|e| !e.hex.eq_ignore_ascii_case(&hex));
        items.insert(0, ColorHistoryEntry { hex, rgb, rgba });
        items.truncate(MAX_COLOR_HISTORY);
        if let Some(parent) = self.path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(&items) {
            let _ = fs::write(&self.path, json);
        }
        items
    }

    pub fn clear(&self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Compressed in-memory archive of recently closed pin windows for instant undo-close recovery.
#[derive(Default)]
pub struct PinArchiveStack {
    entries: Vec<ArchivedPin>,
    total_bytes: usize,
}

struct ArchivedPin {
    png_bytes: Vec<u8>,
    annotations: Vec<AnnotationItem>,
    history_id: Option<String>,
    origin_px: (i32, i32),
    dpi_scale: f32,
}

/// Restored pin payload popped from [`PinArchiveStack`].
pub struct RestoredPinPayload {
    pub image: RgbaBuffer,
    pub annotations: Vec<AnnotationItem>,
    pub history_id: Option<String>,
    pub origin_px: (i32, i32),
    pub dpi_scale: f32,
}

impl PinArchiveStack {
    pub fn push(
        &mut self,
        base: &RgbaBuffer,
        annotations: Vec<AnnotationItem>,
        history_id: Option<String>,
        origin_px: (i32, i32),
        dpi_scale: f32,
    ) {
        let Ok(png_bytes) = encode_image(base, ExportFormat::Png, 100) else {
            return;
        };
        let added_bytes = png_bytes.len();
        self.entries.push(ArchivedPin {
            png_bytes,
            annotations,
            history_id,
            origin_px,
            dpi_scale,
        });
        self.total_bytes = self.total_bytes.saturating_add(added_bytes);
        // Enforce both the entry-count cap and the byte budget, always retaining the newest entry.
        while self.entries.len() > 1
            && (self.entries.len() > MAX_PIN_ARCHIVE || self.total_bytes > MAX_PIN_ARCHIVE_BYTES)
        {
            let removed = self.entries.remove(0);
            self.total_bytes = self.total_bytes.saturating_sub(removed.png_bytes.len());
        }
        if self.entries.len() > MAX_PIN_ARCHIVE {
            self.entries.remove(0);
        }
    }

    pub fn pop(&mut self) -> Option<RestoredPinPayload> {
        let entry = self.entries.pop()?;
        self.total_bytes = self.total_bytes.saturating_sub(entry.png_bytes.len());
        let img = image::load_from_memory(&entry.png_bytes).ok()?.to_rgba8();
        let buf = RgbaBuffer {
            width: img.width(),
            height: img.height(),
            pixels: img.into_raw(),
        };
        Some(RestoredPinPayload {
            image: buf,
            annotations: entry.annotations,
            history_id: entry.history_id,
            origin_px: entry.origin_px,
            dpi_scale: entry.dpi_scale,
        })
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_history_deduplicates_and_caps_at_ten() {
        let path = std::env::temp_dir().join("nanoshot_color_history_test.json");
        let _ = fs::remove_file(&path);
        let store = ColorHistoryStore::with_path(path.clone());
        for i in 0..14u8 {
            store.push([i * 10, i * 5, 200, 255]);
        }
        let list = store.list();
        assert_eq!(list.len(), MAX_COLOR_HISTORY);
        let first_hex = list[0].hex.clone();
        store.push([0, 0, 200, 255]);
        assert_eq!(store.list()[0].hex, "#0000C8");
        assert_ne!(store.list()[0].hex, first_hex);
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn pin_archive_roundtrips_compressed_png() {
        let mut stack = PinArchiveStack::default();
        let img = RgbaBuffer::new_filled(16, 12, [10, 20, 30, 255]);
        stack.push(&img, Vec::new(), None, (100, 200), 1.5);
        let restored = stack.pop().expect("pop archived pin");
        assert_eq!(restored.image, img);
        assert_eq!(restored.origin_px, (100, 200));
        assert!((restored.dpi_scale - 1.5).abs() < 1e-4);
    }
}
