//! Multi-format Quick Look preview decoders (text/code/Markdown, native WinRT PDF with shared LRU
//! cache, pure-Rust Office DOCX/XLSX/PPTX, safe SVG/EXIF/RAW/PSD, Hex dump, archives, and
//! directories) supporting both local filesystem paths and zero-disk-write archive entry bytes.

mod core;
pub mod media_formats;
pub mod office;
pub mod pdf;
pub mod text_md;

pub use self::core::{
    ArchivePreviewMetadata, MAX_ARCHIVE_PREVIEW_ENTRIES, MAX_TEXT_PREVIEW_BYTES,
    language_hint_for_ext, load_archive_preview_metadata, load_preview, load_preview_with_options,
    preview_entry_bytes, preview_entry_bytes_with_options,
};
pub use self::media_formats::{
    MAX_HEX_PREVIEW_BYTES, MAX_SVG_BYTES, MAX_SVG_NODES, extract_raw_or_design_preview_bytes,
    format_hex_bytes, is_raw_or_design_ext, load_and_sanitize_svg, load_and_sanitize_svg_bytes,
    load_hex_preview, load_raw_or_design_preview, parse_exif_meta_from_bytes,
    parse_exif_meta_from_path, probe_image_dimensions, probe_image_dimensions_bytes,
};
pub use self::office::{
    MAX_TOTAL_OFFICE_BYTES, MAX_XML_UNCOMPRESSED_BYTES, load_office_preview,
    parse_office_preview_from_bytes,
};
pub use self::pdf::{
    MAX_PDF_CACHE_BYTES, MAX_PDF_CACHE_PAGES, PdfPageCache, PdfPageCacheKey,
    render_pdf_first_page_from_bytes, render_pdf_page_cached, render_pdf_page_from_bytes,
    shared_pdf_page_cache,
};
pub use self::text_md::{
    decode_utf8_safe_prefix, detect_and_decode_text, highlight_code_lines, load_text_chunk,
    parse_markdown_blocks,
};
