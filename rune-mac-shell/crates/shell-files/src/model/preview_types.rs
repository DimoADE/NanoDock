//! Rich multi-format Quick Look, Inspector, and Photos Wall preview models (`QL`).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Lexical syntax token category for code preview highlighting (`QL-P1-01`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CodeTokenKind {
    Plain,
    Keyword,
    String,
    Comment,
    Number,
    TypeName,
    Function,
    Punctuation,
    Macro,
}

/// UTF-8 byte span inside a line of highlighted source code (`QL-P1-01`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HighlightedSpan {
    pub start: usize,
    pub end: usize,
    pub kind: CodeTokenKind,
}

/// Single numbered line of syntax-highlighted source code (`QL-P1-01`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HighlightedLine {
    pub line_number: usize,
    pub text: String,
    #[serde(default)]
    pub spans: Vec<HighlightedSpan>,
}

/// Structured Markdown block for rich pure-Rust Quick Look rendering (`QL-P1-01`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MarkdownBlock {
    Heading {
        level: u8,
        text: String,
    },
    Paragraph(String),
    CodeBlock {
        language: String,
        code: String,
    },
    ListItem {
        ordered: bool,
        index: usize,
        text: String,
    },
    Quote(String),
    Table {
        headers: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    Image {
        alt: String,
        src: String,
    },
    HorizontalRule,
}

/// Single rasterized PDF page bitmap (`QL-P1-02`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PdfPagePreview {
    pub page_index: u32,
    pub total_pages: u32,
    pub width: u32,
    pub height: u32,
    /// Straight-alpha RGBA8 pixels (`width * height * 4`).
    pub rgba: Vec<u8>,
}

/// Single spreadsheet tab extracted from an `.xlsx` workbook (`QL-P1-03`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfficeSheetPreview {
    pub name: String,
    pub rows: Vec<Vec<String>>,
    pub total_rows: usize,
}

/// Single presentation slide summary extracted from a `.pptx` deck (`QL-P1-03`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfficeSlidePreview {
    pub index: usize,
    pub title: String,
    pub lines: Vec<String>,
}

/// Pure-Rust Office document preview payload (`QL-P1-03`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum OfficeDocPreview {
    Docx {
        paragraphs: Vec<String>,
        tables: Vec<Vec<Vec<String>>>,
        truncated: bool,
    },
    Xlsx {
        sheets: Vec<OfficeSheetPreview>,
        truncated: bool,
    },
    Pptx {
        slides: Vec<OfficeSlidePreview>,
        total_slides: usize,
    },
}

/// Camera and EXIF metadata parsed without heavy native decoders (`QL-P1-04`, `QL-P2-02`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExifPhotoMeta {
    pub width: u32,
    pub height: u32,
    pub orientation: u16,
    pub date_taken_unix_secs: Option<i64>,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens: Option<String>,
    pub f_number: Option<String>,
    pub exposure_time: Option<String>,
    pub iso: Option<u32>,
    pub focal_length: Option<String>,
}

/// Sanitized vector SVG preview payload (`QL-P1-04`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SvgPreviewData {
    pub width: u32,
    pub height: u32,
    pub sanitized_svg: String,
    pub byte_len: usize,
    pub node_count: usize,
}

/// Single 16-byte row in a hexadecimal binary preview (`QL-P2-03`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HexLine {
    pub offset: u64,
    pub hex_bytes: String,
    pub ascii: String,
}

/// Virtualized 64 KiB read-only Hex + ASCII preview payload (`QL-P2-03`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HexPreviewData {
    pub total_bytes: u64,
    pub offset: u64,
    pub lines: Vec<HexLine>,
    pub truncated: bool,
}

/// Media stream metadata for the process-isolated GPU video/audio preview player (`QL-P2-01`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaPlaybackMeta {
    pub path: PathBuf,
    pub extension: String,
    pub size_bytes: u64,
    pub duration_ms: Option<u64>,
    pub width: u32,
    pub height: u32,
    pub is_video: bool,
    pub has_audio: bool,
    pub poster_width: u32,
    pub poster_height: u32,
    #[serde(default)]
    pub poster_rgba: Vec<u8>,
}
