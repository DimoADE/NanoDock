//! Pure Module 4 (`QL`) data mapping, viewport window math, EXIF formatting, RGBA rotation,
//! copy-text extraction, and Miller Columns ancestor chain computation.

use std::path::{Path, PathBuf};

use nano_i18n::UiLocale;
use rune::Pixels;
use shell_files::{
    CodeTokenKind, ExifPhotoMeta, HexPreviewData, HighlightedLine, MarkdownBlock,
    MediaPlaybackMeta, OfficeDocPreview, PdfPagePreview, PreviewContent,
};
use shell_win32::snap_thumbnail_tier_px;

use crate::ui::{
    FilesViewMode, NanoFilesState, QlExifStrip, QlHexLine, QlHexView, QlHighlightedLine,
    QlHighlightedSpan, QlMarkdownBlock, QlOfficeDoc, QlOfficeSheet, QlOfficeSlide, QlPdfState,
    QlSyntaxTokenKind, QlVideoPlayerState, QuickLookPreviewKind, list_row_height_dip,
};

use super::mapping::format_file_size;

pub(super) const THUMB_OVERSCAN_ITEMS: usize = 24;

/// Viewport geometry snapshot used for prioritized thumbnail scheduling (`QL-P0-01`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct ViewportThumbParams {
    pub(crate) scroll_offset: f32,
    pub(crate) viewport_w: f32,
    pub(crate) viewport_h: f32,
    pub(crate) view_mode: FilesViewMode,
    pub(crate) grid_zoom_px: f32,
    pub(crate) photos_row_height: f32,
    pub(crate) compact_rows: bool,
    pub(crate) scale: f32,
}

impl ViewportThumbParams {
    pub(super) fn from_ui(state: &NanoFilesState, window_w: f32, scale: f32) -> Self {
        let scroll_offset = state
            .active_tab()
            .map_or(0.0, |tab| tab.scroll_offset.max(0.0));
        let viewport_w = (window_w - state.effective_sidebar_width()).max(240.0);
        Self {
            scroll_offset,
            viewport_w,
            viewport_h: state.viewport_height.max(160.0),
            view_mode: state.view_mode,
            grid_zoom_px: state.grid_zoom_px,
            photos_row_height: state.photos_row_height,
            compact_rows: state.compact_rows,
            scale: scale.max(1.0),
        }
    }
}

/// Computes `(visible_start, visible_end, window_start, window_end)` entry index ranges for
/// viewport-linked thumbnail scheduling with a 24-item overscan ring (`QL-P0-01`).
#[must_use]
pub(crate) fn compute_viewport_thumbnail_window(
    entry_count: usize,
    params: ViewportThumbParams,
) -> (usize, usize, usize, usize) {
    if entry_count == 0 {
        return (0, 0, 0, 0);
    }
    let scroll = params.scroll_offset.max(0.0);
    let vp_h = params.viewport_h.max(120.0);
    let (vis_start, vis_end) = match params.view_mode {
        FilesViewMode::List => {
            let stride = list_row_height_dip(params.compact_rows).max(18.0);
            let start = (scroll / stride).floor() as usize;
            let count = (vp_h / stride).ceil() as usize + 1;
            (start.min(entry_count), start.saturating_add(count).min(entry_count))
        }
        FilesViewMode::Columns => {
            let stride = 28.0_f32;
            let start = (scroll / stride).floor() as usize;
            let count = (vp_h / stride).ceil() as usize + 1;
            (start.min(entry_count), start.saturating_add(count).min(entry_count))
        }
        FilesViewMode::Grid => {
            let zoom = params.grid_zoom_px.clamp(72.0, 220.0);
            let usable_w = (params.viewport_w - 28.0).max(zoom);
            let cols = (((usable_w + 10.0) / (zoom + 10.0)).floor() as usize).max(1);
            let stride = (zoom + 12.0).max(64.0);
            let row_start = (scroll / stride).floor() as usize;
            let row_count = (vp_h / stride).ceil() as usize + 1;
            let start = row_start.saturating_mul(cols).min(entry_count);
            let end = row_start.saturating_add(row_count).saturating_mul(cols).min(entry_count);
            (start, end)
        }
        FilesViewMode::Photos => {
            let row_h = params.photos_row_height.clamp(96.0, 320.0);
            let approx_tile_w = (row_h * 1.25).max(80.0);
            let cols = (((params.viewport_w - 104.0).max(approx_tile_w)) / approx_tile_w)
                .floor()
                .max(1.0) as usize;
            let stride = row_h + 8.0;
            let row_start = (scroll / stride).floor() as usize;
            let row_count = (vp_h / stride).ceil() as usize + 2;
            let start = row_start.saturating_mul(cols).min(entry_count);
            let end = row_start.saturating_add(row_count).saturating_mul(cols).min(entry_count);
            (start, end)
        }
    };
    let win_start = vis_start.saturating_sub(THUMB_OVERSCAN_ITEMS);
    let win_end = vis_end.saturating_add(THUMB_OVERSCAN_ITEMS).min(entry_count);
    (vis_start, vis_end, win_start, win_end)
}

/// Computes the discrete thumbnail tier (`96` / `192` / `384` px) for the active view mode and
/// zoom level via `shell_win32::snap_thumbnail_tier_px` (`QL-P0-04`).
#[must_use]
pub(crate) fn target_thumbnail_px_for_view(params: ViewportThumbParams) -> u32 {
    let raw_dip = match params.view_mode {
        FilesViewMode::List | FilesViewMode::Columns => 48.0,
        FilesViewMode::Grid => params.grid_zoom_px.clamp(72.0, 220.0),
        FilesViewMode::Photos => (params.photos_row_height.clamp(96.0, 320.0) * 1.25).min(384.0),
    };
    snap_thumbnail_tier_px((raw_dip * params.scale.clamp(1.0, 2.5)).round() as u32)
}

/// Validates RGBA buffer dimensions and builds a [`rune::Pixels`] surface.
#[must_use]
pub(super) fn pixels_from_rgba_checked(width: u32, height: u32, rgba: &[u8]) -> Option<Pixels> {
    let expected = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
    if expected > 0 && rgba.len() == expected {
        Some(Pixels::from_rgba(width, height, rgba.to_vec()))
    } else {
        None
    }
}

/// Maps `ExifPhotoMeta` into a compact Quick Look / Inspector EXIF pill strip (`QL-P1-04`).
#[must_use]
pub(crate) fn map_exif_to_strip(exif: &ExifPhotoMeta) -> QlExifStrip {
    let camera = match (exif.camera_make.as_deref(), exif.camera_model.as_deref()) {
        (Some(make), Some(model)) => {
            let (mk, md) = (make.trim(), model.trim());
            if md.to_ascii_lowercase().starts_with(&mk.to_ascii_lowercase()) {
                Some(md.to_owned())
            } else if !mk.is_empty() && !md.is_empty() {
                Some(format!("{mk} {md}"))
            } else if !md.is_empty() {
                Some(md.to_owned())
            } else {
                (!mk.is_empty()).then(|| mk.to_owned())
            }
        }
        (None, Some(model)) => (!model.trim().is_empty()).then(|| model.trim().to_owned()),
        (Some(make), None) => (!make.trim().is_empty()).then(|| make.trim().to_owned()),
        (None, None) => None,
    };
    let mut parts = Vec::new();
    if let Some(fl) = exif.focal_length.as_deref().filter(|v| !v.trim().is_empty()) {
        parts.push(fl.trim().to_owned());
    }
    if let Some(f) = exif.f_number.as_deref().filter(|v| !v.trim().is_empty()) {
        parts.push(f.trim().to_owned());
    }
    if let Some(exp) = exif.exposure_time.as_deref().filter(|v| !v.trim().is_empty()) {
        parts.push(exp.trim().to_owned());
    }
    if let Some(iso) = exif.iso {
        parts.push(format!("ISO {iso}"));
    }
    QlExifStrip {
        camera,
        lens: exif
            .lens
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned),
        settings_line: (!parts.is_empty()).then(|| parts.join(" · ")),
        dimensions: (exif.width > 0 && exif.height > 0)
            .then(|| format!("{} × {}", exif.width, exif.height)),
    }
}

/// Formats a compact one-line EXIF caption for Photos Wall tiles (`QL-P2-02`).
#[must_use]
pub(crate) fn format_exif_summary(exif: &ExifPhotoMeta) -> Option<String> {
    let strip = map_exif_to_strip(exif);
    strip.settings_line.or(strip.camera).or(strip.dimensions)
}

/// Converts `shell_files::HighlightedLine` records into UI [`QlHighlightedLine`] spans (`QL-P1-01`).
#[must_use]
pub(crate) fn map_highlighted_lines_v4(lines: &[HighlightedLine]) -> Vec<QlHighlightedLine> {
    lines
        .iter()
        .map(|line| {
            let mut spans = Vec::new();
            let len = line.text.len();
            let mut cursor = 0usize;
            for sp in &line.spans {
                let s = sp.start.min(len);
                let e = sp.end.min(len);
                if s < cursor
                    || s >= e
                    || !line.text.is_char_boundary(s)
                    || !line.text.is_char_boundary(e)
                {
                    continue;
                }
                if s > cursor {
                    spans.push(QlHighlightedSpan {
                        text: line.text[cursor..s].to_owned(),
                        kind: QlSyntaxTokenKind::Plain,
                    });
                }
                spans.push(QlHighlightedSpan {
                    text: line.text[s..e].to_owned(),
                    kind: map_code_token_kind(sp.kind),
                });
                cursor = e;
            }
            if cursor < len {
                spans.push(QlHighlightedSpan {
                    text: line.text[cursor..].to_owned(),
                    kind: QlSyntaxTokenKind::Plain,
                });
            }
            QlHighlightedLine {
                line_no: line.line_number,
                spans,
            }
        })
        .collect()
}

fn map_code_token_kind(kind: CodeTokenKind) -> QlSyntaxTokenKind {
    match kind {
        CodeTokenKind::Keyword | CodeTokenKind::Macro => QlSyntaxTokenKind::Keyword,
        CodeTokenKind::String => QlSyntaxTokenKind::String,
        CodeTokenKind::Comment => QlSyntaxTokenKind::Comment,
        CodeTokenKind::Number => QlSyntaxTokenKind::Number,
        CodeTokenKind::TypeName => QlSyntaxTokenKind::Type,
        CodeTokenKind::Function => QlSyntaxTokenKind::Function,
        CodeTokenKind::Plain | CodeTokenKind::Punctuation => QlSyntaxTokenKind::Plain,
    }
}

/// Converts `shell_files::MarkdownBlock` elements into UI [`QlMarkdownBlock`] items (`QL-P1-01`).
#[must_use]
pub(crate) fn map_markdown_blocks_v4(blocks: &[MarkdownBlock]) -> Vec<QlMarkdownBlock> {
    blocks
        .iter()
        .map(|block| match block {
            MarkdownBlock::Heading { level, text } => QlMarkdownBlock::Heading {
                level: *level,
                text: text.clone(),
            },
            MarkdownBlock::Paragraph(p) => QlMarkdownBlock::Paragraph(p.clone()),
            MarkdownBlock::Quote(q) => QlMarkdownBlock::Blockquote(q.clone()),
            MarkdownBlock::CodeBlock { language, code } => QlMarkdownBlock::CodeBlock {
                language: (!language.is_empty()).then(|| language.clone()),
                code: code.clone(),
            },
            MarkdownBlock::ListItem {
                ordered,
                index,
                text,
            } => QlMarkdownBlock::ListItem {
                ordered: *ordered,
                index: *index,
                text: text.clone(),
            },
            MarkdownBlock::Table { headers, rows } => QlMarkdownBlock::Table {
                headers: headers.clone(),
                rows: rows.clone(),
            },
            MarkdownBlock::Image { alt, src } => QlMarkdownBlock::Paragraph(if alt.is_empty() {
                src.clone()
            } else {
                format!("[{alt}] ({src})")
            }),
            MarkdownBlock::HorizontalRule => QlMarkdownBlock::ThematicBreak,
        })
        .collect()
}

/// Converts `shell_files::OfficeDocPreview` into UI [`QlOfficeDoc`] (`QL-P1-03`).
#[must_use]
pub(crate) fn map_office_doc_v4(doc: &OfficeDocPreview) -> QlOfficeDoc {
    match doc {
        OfficeDocPreview::Docx {
            paragraphs, tables, ..
        } => {
            let mut combined = paragraphs.clone();
            for table in tables {
                if table.is_empty() {
                    continue;
                }
                let mut rows_text = Vec::with_capacity(table.len());
                for row in table {
                    let line = row
                        .iter()
                        .map(|cell| cell.trim())
                        .collect::<Vec<_>>()
                        .join(" | ");
                    if !line.trim().is_empty() {
                        rows_text.push(line);
                    }
                }
                if !rows_text.is_empty() {
                    combined.push(rows_text.join("\n"));
                }
            }
            QlOfficeDoc::Docx {
                paragraphs: combined,
            }
        }
        OfficeDocPreview::Xlsx { sheets, .. } => QlOfficeDoc::Xlsx {
            sheets: sheets
                .iter()
                .map(|sheet| QlOfficeSheet {
                    name: sheet.name.clone(),
                    rows: sheet.rows.clone(),
                })
                .collect(),
            active_sheet: 0,
        },
        OfficeDocPreview::Pptx { slides, .. } => QlOfficeDoc::Pptx {
            slides: slides
                .iter()
                .map(|slide| QlOfficeSlide {
                    index: slide.index,
                    title: slide.title.clone(),
                    body_lines: slide.lines.clone(),
                })
                .collect(),
        },
    }
}

/// Converts `shell_files::HexPreviewData` into UI [`QlHexView`] (`QL-P2-03`).
#[must_use]
pub(crate) fn map_hex_view_v4(hex: &HexPreviewData) -> QlHexView {
    let lines = hex
        .lines
        .iter()
        .map(|line| {
            let bytes: Vec<u8> = line
                .hex_bytes
                .split_whitespace()
                .filter_map(|tok| u8::from_str_radix(tok, 16).ok())
                .collect();
            QlHexLine {
                offset: line.offset,
                bytes,
                ascii: line.ascii.clone(),
            }
        })
        .collect();
    QlHexView {
        total_bytes: hex.total_bytes,
        offset: hex.offset,
        lines,
        truncated: hex.truncated,
    }
}

fn map_pdf_preview(total_pages: u32, first_page: Option<&PdfPagePreview>) -> QlPdfState {
    let (page_index, width, height, pixels) = match first_page {
        Some(page) => (
            page.page_index as usize,
            page.width,
            page.height,
            pixels_from_rgba_checked(page.width, page.height, &page.rgba),
        ),
        None => (0, 0, 0, None),
    };
    QlPdfState {
        page_index,
        total_pages: total_pages.max(1) as usize,
        pixels,
        width,
        height,
    }
}

fn map_video_audio_preview(meta: &MediaPlaybackMeta) -> QlVideoPlayerState {
    let title = meta
        .path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| meta.extension.to_ascii_uppercase());
    let px = pixels_from_rgba_checked(meta.poster_width, meta.poster_height, &meta.poster_rgba);
    QlVideoPlayerState {
        is_video: meta.is_video,
        playing: false,
        position_ms: 0,
        duration_ms: meta.duration_ms.unwrap_or(0),
        volume: 1.0,
        muted: false,
        fullscreen: false,
        frame_pixels: px,
        frame_w: if meta.poster_width > 0 { meta.poster_width } else { meta.width },
        frame_h: if meta.poster_height > 0 { meta.poster_height } else { meta.height },
        title,
    }
}

/// Maps any `shell_files::PreviewContent` variant into `(QuickLookPreviewKind, Option<QlExifStrip>)`.
#[must_use]
pub(crate) fn map_preview_content_v4(
    content: &PreviewContent,
    locale: UiLocale,
    image_pixels: Option<Pixels>,
) -> (QuickLookPreviewKind, Option<QlExifStrip>) {
    let s = shell_ui::i18n::files::files_strings(locale);
    match content {
        PreviewContent::Image { width, height, .. } => {
            (QuickLookPreviewKind::Image(image_pixels, *width, *height), None)
        }
        PreviewContent::Text {
            text,
            truncated,
            language_hint,
            ..
        } => (
            QuickLookPreviewKind::Text {
                content: text.clone(),
                language: language_hint.clone(),
                truncated: *truncated,
            },
            None,
        ),
        PreviewContent::HighlightedText {
            lines,
            encoding,
            language_hint,
            total_bytes,
            has_more,
        } => (
            QuickLookPreviewKind::HighlightedCode {
                lines: map_highlighted_lines_v4(lines),
                language: language_hint.clone(),
                encoding: encoding.clone(),
                has_more: *has_more,
                total_bytes: *total_bytes,
            },
            None,
        ),
        PreviewContent::Markdown {
            blocks,
            raw_text,
            truncated,
        } => (
            QuickLookPreviewKind::Markdown {
                blocks: map_markdown_blocks_v4(blocks),
                raw_text: raw_text.clone(),
                truncated: *truncated,
            },
            None,
        ),
        PreviewContent::Pdf {
            total_pages,
            first_page,
            ..
        } => (
            QuickLookPreviewKind::Pdf(map_pdf_preview(*total_pages, first_page.as_ref())),
            None,
        ),
        PreviewContent::Office { doc, .. } => {
            (QuickLookPreviewKind::Office(map_office_doc_v4(doc)), None)
        }
        PreviewContent::Svg(svg) => (
            QuickLookPreviewKind::Svg {
                svg_markup: svg.sanitized_svg.clone(),
                width: svg.width,
                height: svg.height,
            },
            None,
        ),
        PreviewContent::EmbeddedImage {
            width,
            height,
            rgba,
            exif,
            ..
        } => {
            let px = image_pixels.or_else(|| pixels_from_rgba_checked(*width, *height, rgba));
            (
                QuickLookPreviewKind::Image(px, *width, *height),
                exif.as_ref().map(map_exif_to_strip),
            )
        }
        PreviewContent::Hex(hex) => (QuickLookPreviewKind::Hex(map_hex_view_v4(hex)), None),
        PreviewContent::VideoAudio(meta) => {
            (QuickLookPreviewKind::VideoAudio(map_video_audio_preview(meta)), None)
        }
        PreviewContent::Archive {
            entries,
            total_entries,
        } => (
            QuickLookPreviewKind::Archive {
                items: entries
                    .iter()
                    .map(|e| {
                        let sz = if e.is_dir {
                            s.kind_folder.to_owned()
                        } else {
                            format_file_size(Some(e.size_bytes))
                        };
                        (e.path.clone(), sz)
                    })
                    .collect(),
                total: *total_entries,
            },
            None,
        ),
        PreviewContent::Directory {
            item_count,
            total_bytes,
        } => (
            QuickLookPreviewKind::Directory {
                item_count: *item_count,
                total_size: format_file_size(Some(*total_bytes)),
            },
            None,
        ),
        PreviewContent::MediaMeta {
            extension,
            size_bytes,
            ..
        }
        | PreviewContent::Unsupported {
            extension,
            size_bytes,
        } => {
            let kind = if extension.is_empty() {
                s.kind_document.to_owned()
            } else {
                extension.to_ascii_uppercase()
            };
            (
                QuickLookPreviewKind::Meta {
                    detail: format!("{kind} · {}", format_file_size(Some(*size_bytes))),
                },
                None,
            )
        }
    }
}

/// Rotates a straight-alpha RGBA8 buffer by `0`, `90`, `180`, or `270` degrees clockwise.
#[must_use]
pub(crate) fn rotate_rgba_90_steps(
    width: u32,
    height: u32,
    rgba: &[u8],
    rotation_deg: i16,
) -> (u32, u32, Vec<u8>) {
    let steps = (rotation_deg.rem_euclid(360) / 90) % 4;
    let w = width as usize;
    let h = height as usize;
    if steps == 0 || w == 0 || h == 0 || rgba.len() != w * h * 4 {
        return (width, height, rgba.to_vec());
    }
    let (out_w, out_h) = if steps % 2 == 1 { (h, w) } else { (w, h) };
    let mut out = vec![0u8; out_w * out_h * 4];
    for y in 0..h {
        for x in 0..w {
            let (nx, ny) = match steps {
                1 => (h - 1 - y, x),
                2 => (w - 1 - x, h - 1 - y),
                _ => (y, w - 1 - x),
            };
            let src = (y * w + x) * 4;
            let dst = (ny * out_w + nx) * 4;
            out[dst..dst + 4].copy_from_slice(&rgba[src..src + 4]);
        }
    }
    (out_w as u32, out_h as u32, out)
}

/// Extracts plain copyable text from rich Quick Look payloads (`QL-P0-03`).
#[must_use]
pub(crate) fn extract_quick_look_copy_text(kind: &QuickLookPreviewKind) -> Option<String> {
    match kind {
        QuickLookPreviewKind::Text { content, .. } if !content.is_empty() => Some(content.clone()),
        QuickLookPreviewKind::HighlightedCode { lines, .. } if !lines.is_empty() => Some(
            lines
                .iter()
                .map(|line| line.spans.iter().map(|s| s.text.as_str()).collect::<String>())
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        QuickLookPreviewKind::Markdown { raw_text, .. } if !raw_text.is_empty() => {
            Some(raw_text.clone())
        }
        QuickLookPreviewKind::Office(doc) => Some(match doc {
            QlOfficeDoc::Docx { paragraphs } => paragraphs.join("\n\n"),
            QlOfficeDoc::Xlsx {
                sheets,
                active_sheet,
            } => sheets
                .get((*active_sheet).min(sheets.len().saturating_sub(1)))
                .map(|s| s.rows.iter().map(|r| r.join("\t")).collect::<Vec<_>>().join("\n"))
                .unwrap_or_default(),
            QlOfficeDoc::Pptx { slides } => slides
                .iter()
                .map(|s| format!("# {}\n{}", s.title, s.body_lines.join("\n")))
                .collect::<Vec<_>>()
                .join("\n\n"),
        }),
        QuickLookPreviewKind::Svg { svg_markup, .. } if !svg_markup.is_empty() => {
            Some(svg_markup.clone())
        }
        QuickLookPreviewKind::Hex(hex) if !hex.lines.is_empty() => Some(
            hex.lines
                .iter()
                .map(|l| format!("{:08X}  {}", l.offset, l.ascii))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        _ => None,
    }
}

/// Builds the ancestor chain ending at `active_dir`, bounded to `max_levels` columns (`QL-P0-02`).
#[must_use]
pub(crate) fn collect_miller_ancestor_chain(active_dir: &Path, max_levels: usize) -> Vec<PathBuf> {
    if active_dir.as_os_str().is_empty() || max_levels == 0 {
        return Vec::new();
    }
    let mut chain = Vec::new();
    let mut cur = Some(active_dir);
    while let Some(dir) = cur {
        chain.push(dir.to_path_buf());
        if chain.len() >= max_levels {
            break;
        }
        cur = dir.parent().filter(|p| !p.as_os_str().is_empty() && *p != dir);
    }
    chain.reverse();
    chain
}
