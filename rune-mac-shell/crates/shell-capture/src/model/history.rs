use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::annotation::AnnotationItem;
use super::canvas::RgbaBuffer;

/// Metadata persisted in the shot history index for each saved screenshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntryMeta {
    pub id: String,
    pub created_unix_ms: u64,
    pub width: u32,
    pub height: u32,
    pub annotation_count: usize,
    pub image_file: String,
    pub annotations_file: String,
    pub thumb_file: String,
    /// Human-readable source application name captured with this screenshot (empty if desktop/unknown).
    #[serde(default)]
    pub source_app: String,
    /// Parent screenshot ID when this entry is an annotated image derived from a base capture.
    #[serde(default)]
    pub parent_id: Option<String>,
}

impl HistoryEntryMeta {
    /// Returns `true` when this history entry represents an annotated derivative image.
    #[must_use]
    pub fn is_annotated_image(&self) -> bool {
        self.parent_id.is_some()
    }
}

/// Lightweight history item loaded for browsing (thumbnail + vector annotations, no full image).
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryRecord {
    pub meta: HistoryEntryMeta,
    pub annotations: Vec<AnnotationItem>,
    pub thumbnail: Option<RgbaBuffer>,
}

/// Supported image output encodings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExportFormat {
    Png,
    Jpeg,
    WebP,
}

impl ExportFormat {
    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::WebP => "webp",
        }
    }
}

/// Options governing file naming, destination directory, and image encoding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportOptions {
    pub format: ExportFormat,
    pub jpeg_quality: u32,
    pub directory: PathBuf,
    pub file_name_template: String,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            format: ExportFormat::Png,
            jpeg_quality: 92,
            directory: PathBuf::new(),
            file_name_template: "NanoShot_{YYYYMMDD}_{HHMMSS}".to_string(),
        }
    }
}
