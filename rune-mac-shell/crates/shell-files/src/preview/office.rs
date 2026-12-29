//! Pure-Rust OpenXML Office document preview decoders (`.docx`, `.xlsx`, `.pptx`) using `zip` +
//! `roxmltree` with strict DTD-disabled parsing and decompression byte caps (`QL-P1-03`).

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Cursor, Read};
use std::path::Path;

use roxmltree::{Document, Node, ParsingOptions};
use zip::ZipArchive;

use crate::model::path_ext::to_extended_win32_path;
use crate::model::{OfficeDocPreview, OfficeSheetPreview, OfficeSlidePreview};
use crate::win_shell::cloud::is_online_only_path;

/// Maximum uncompressed XML bytes permitted for a single OpenXML archive part (8 MiB).
pub const MAX_XML_UNCOMPRESSED_BYTES: usize = 8 * 1024 * 1024;
/// Maximum cumulative uncompressed bytes decoded across all XML parts in an Office file (16 MiB).
pub const MAX_TOTAL_OFFICE_BYTES: usize = 16 * 1024 * 1024;
/// Maximum raw file bytes read from disk when loading an Office container (32 MiB).
const MAX_OFFICE_CONTAINER_BYTES: u64 = 32 * 1024 * 1024;

const MAX_DOCX_PARAGRAPHS: usize = 400;
const MAX_DOCX_TABLES: usize = 20;
const MAX_XLSX_SHEETS: usize = 16;
const MAX_XLSX_ROWS: usize = 200;
const MAX_XLSX_COLS: usize = 24;
const MAX_PPTX_SLIDES: usize = 60;
const MAX_XML_NODES: u32 = 250_000;

/// Loads an Office preview (`.docx`, `.xlsx`, `.pptx`) from disk with strict `OnlineOnly` guard.
pub fn load_office_preview(path: &Path, ext: &str) -> io::Result<OfficeDocPreview> {
    let io_path = to_extended_win32_path(path);
    if is_online_only_path(&io_path) {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "cloud online-only placeholder; download required before previewing Office document",
        ));
    }

    let mut file = File::open(&io_path)?;
    let meta = file.metadata()?;
    if meta.len() > MAX_OFFICE_CONTAINER_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "Office document exceeds preview size cap ({} > {MAX_OFFICE_CONTAINER_BYTES} bytes)",
                meta.len()
            ),
        ));
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.by_ref()
        .take(MAX_OFFICE_CONTAINER_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_OFFICE_CONTAINER_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Office document exceeded preview read limit",
        ));
    }
    parse_office_preview_from_bytes(ext, &bytes)
}

/// Parses an OpenXML Office preview directly from in-memory bytes (zero disk writes).
pub fn parse_office_preview_from_bytes(ext: &str, bytes: &[u8]) -> io::Result<OfficeDocPreview> {
    let mut archive = ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("invalid Office ZIP: {e}")))?;
    let mut total_budget = 0usize;

    match ext.to_ascii_lowercase().as_str() {
        "docx" => parse_docx(&mut archive, &mut total_budget),
        "xlsx" => parse_xlsx(&mut archive, &mut total_budget),
        "pptx" => parse_pptx(&mut archive, &mut total_budget),
        other => Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("unsupported Office extension: {other}"),
        )),
    }
}

fn parse_xml_safe(xml: &str) -> io::Result<Document<'_>> {
    let opts = ParsingOptions {
        allow_dtd: false,
        nodes_limit: MAX_XML_NODES,
        ..ParsingOptions::default()
    };
    Document::parse_with_options(xml, opts)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("invalid Office XML: {e}")))
}

fn read_zip_part_utf8(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    part_name: &str,
    total_budget: &mut usize,
) -> io::Result<Option<String>> {
    let mut entry = match archive.by_name(part_name) {
        Ok(e) => e,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(e) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("failed to read Office part {part_name}: {e}"),
            ));
        }
    };

    if entry.size() as usize > MAX_XML_UNCOMPRESSED_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("Office XML part {part_name} exceeds {MAX_XML_UNCOMPRESSED_BYTES} byte limit"),
        ));
    }

    let remaining = MAX_TOTAL_OFFICE_BYTES.saturating_sub(*total_budget);
    let read_cap = remaining.min(MAX_XML_UNCOMPRESSED_BYTES);
    let mut buf = Vec::with_capacity((entry.size() as usize).min(read_cap));
    entry
        .by_ref()
        .take((read_cap + 1) as u64)
        .read_to_end(&mut buf)?;

    if buf.len() > read_cap {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("Office XML part {part_name} exceeded decompressed safety budget"),
        ));
    }
    *total_budget = total_budget.saturating_add(buf.len());
    let text = String::from_utf8(buf)
        .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
    Ok(Some(text))
}

// ---------------------------------------------------------------------------
// DOCX (`word/document.xml`)
// ---------------------------------------------------------------------------

fn parse_docx(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    total_budget: &mut usize,
) -> io::Result<OfficeDocPreview> {
    let xml = read_zip_part_utf8(archive, "word/document.xml", total_budget)?.ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidData, "missing word/document.xml")
    })?;
    let doc = parse_xml_safe(&xml)?;

    let body = doc
        .descendants()
        .find(|n| n.is_element() && n.tag_name().name() == "body")
        .unwrap_or_else(|| doc.root_element());

    let mut paragraphs = Vec::new();
    let mut tables = Vec::new();
    let mut truncated = false;

    for child in body.children().filter(Node::is_element) {
        match child.tag_name().name() {
            "p" => {
                if paragraphs.len() >= MAX_DOCX_PARAGRAPHS {
                    truncated = true;
                    continue;
                }
                let text = collect_docx_paragraph_text(child);
                if !text.is_empty() {
                    paragraphs.push(text);
                }
            }
            "tbl" => {
                if tables.len() >= MAX_DOCX_TABLES {
                    truncated = true;
                    continue;
                }
                let table = collect_docx_table(child);
                if !table.is_empty() {
                    tables.push(table);
                }
            }
            _ => {}
        }
    }

    Ok(OfficeDocPreview::Docx {
        paragraphs,
        tables,
        truncated,
    })
}

fn collect_docx_paragraph_text(p_node: Node<'_, '_>) -> String {
    let mut out = String::new();
    for node in p_node.descendants().filter(Node::is_element) {
        match node.tag_name().name() {
            "t" => {
                if let Some(t) = node.text() {
                    out.push_str(t);
                }
            }
            "tab" => out.push('\t'),
            "br" | "cr" => out.push('\n'),
            _ => {}
        }
    }
    out.trim().to_string()
}

fn collect_docx_table(tbl_node: Node<'_, '_>) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    for tr in tbl_node
        .children()
        .filter(|n| n.is_element() && n.tag_name().name() == "tr")
    {
        let mut cells = Vec::new();
        for tc in tr
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == "tc")
        {
            let mut cell_parts = Vec::new();
            for p in tc
                .children()
                .filter(|n| n.is_element() && n.tag_name().name() == "p")
            {
                let text = collect_docx_paragraph_text(p);
                if !text.is_empty() {
                    cell_parts.push(text);
                }
            }
            cells.push(cell_parts.join(" "));
        }
        if !cells.is_empty() {
            rows.push(cells);
        }
    }
    rows
}

// ---------------------------------------------------------------------------
// XLSX (`xl/workbook.xml`, `xl/sharedStrings.xml`, `xl/worksheets/sheet*.xml`)
// ---------------------------------------------------------------------------

fn parse_xlsx(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    total_budget: &mut usize,
) -> io::Result<OfficeDocPreview> {
    let workbook_xml =
        read_zip_part_utf8(archive, "xl/workbook.xml", total_budget)?.ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "missing xl/workbook.xml")
        })?;
    let rels_map = parse_xlsx_rels(archive, total_budget)?;
    let shared_strings = parse_xlsx_shared_strings(archive, total_budget)?;

    let wb_doc = parse_xml_safe(&workbook_xml)?;
    let mut sheet_targets = Vec::new();
    for (idx, node) in wb_doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "sheet")
        .enumerate()
    {
        let name = node
            .attribute("name")
            .map(str::to_string)
            .unwrap_or_else(|| format!("Sheet{}", idx + 1));
        let rel_id = node
            .attributes()
            .find(|a| a.name() == "id")
            .map(|a| a.value().to_string());
        let target = rel_id
            .as_deref()
            .and_then(|id| rels_map.get(id).cloned())
            .unwrap_or_else(|| format!("xl/worksheets/sheet{}.xml", idx + 1));
        sheet_targets.push((name, target));
    }

    let mut truncated = sheet_targets.len() > MAX_XLSX_SHEETS;
    let mut sheets = Vec::with_capacity(sheet_targets.len().min(MAX_XLSX_SHEETS));

    for (name, target) in sheet_targets.into_iter().take(MAX_XLSX_SHEETS) {
        let Some(sheet_xml) = read_zip_part_utf8(archive, &target, total_budget)? else {
            continue;
        };
        let (sheet_preview, sheet_truncated) =
            parse_xlsx_sheet(&name, &sheet_xml, &shared_strings)?;
        if sheet_truncated {
            truncated = true;
        }
        sheets.push(sheet_preview);
    }

    Ok(OfficeDocPreview::Xlsx { sheets, truncated })
}

fn parse_xlsx_rels(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    total_budget: &mut usize,
) -> io::Result<HashMap<String, String>> {
    let mut map = HashMap::new();
    let Some(xml) = read_zip_part_utf8(archive, "xl/_rels/workbook.xml.rels", total_budget)? else {
        return Ok(map);
    };
    let doc = parse_xml_safe(&xml)?;
    for rel in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "Relationship")
    {
        if let (Some(id), Some(target)) = (rel.attribute("Id"), rel.attribute("Target")) {
            let normalized = target.trim_start_matches('/');
            let full = if normalized.starts_with("xl/") {
                normalized.to_string()
            } else {
                format!("xl/{normalized}")
            };
            map.insert(id.to_string(), full);
        }
    }
    Ok(map)
}

fn parse_xlsx_shared_strings(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    total_budget: &mut usize,
) -> io::Result<Vec<String>> {
    let Some(xml) = read_zip_part_utf8(archive, "xl/sharedStrings.xml", total_budget)? else {
        return Ok(Vec::new());
    };
    let doc = parse_xml_safe(&xml)?;
    let mut strings = Vec::new();
    for si in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "si")
    {
        let mut s = String::new();
        for t in si
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "t")
        {
            if let Some(txt) = t.text() {
                s.push_str(txt);
            }
        }
        strings.push(s);
    }
    Ok(strings)
}

fn parse_xlsx_sheet(
    name: &str,
    xml: &str,
    shared_strings: &[String],
) -> io::Result<(OfficeSheetPreview, bool)> {
    let doc = parse_xml_safe(xml)?;
    let mut rows = Vec::new();
    let mut total_rows = 0usize;
    let mut truncated = false;

    for row_node in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "row")
    {
        total_rows += 1;
        if rows.len() >= MAX_XLSX_ROWS {
            truncated = true;
            continue;
        }
        let mut row_cells: Vec<String> = Vec::new();
        for (fallback_col, cell) in row_node
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == "c")
            .enumerate()
        {
            let col_idx = cell
                .attribute("r")
                .and_then(parse_a1_col_index)
                .unwrap_or(fallback_col);
            if col_idx >= MAX_XLSX_COLS {
                truncated = true;
                continue;
            }
            if row_cells.len() <= col_idx {
                row_cells.resize(col_idx + 1, String::new());
            }
            row_cells[col_idx] = extract_xlsx_cell_value(cell, shared_strings);
        }
        rows.push(row_cells);
    }

    Ok((
        OfficeSheetPreview {
            name: name.to_string(),
            rows,
            total_rows,
        },
        truncated,
    ))
}

fn parse_a1_col_index(cell_ref: &str) -> Option<usize> {
    let mut col: usize = 0;
    let mut seen_letter = false;
    for b in cell_ref.bytes() {
        if b.is_ascii_alphabetic() {
            seen_letter = true;
            let val = usize::from(b.to_ascii_uppercase() - b'A') + 1;
            col = col.checked_mul(26)?.checked_add(val)?;
        } else {
            break;
        }
    }
    seen_letter.then(|| col.saturating_sub(1))
}

fn extract_xlsx_cell_value(cell: Node<'_, '_>, shared_strings: &[String]) -> String {
    let cell_type = cell.attribute("t").unwrap_or("");
    if cell_type == "inlineStr" {
        let mut s = String::new();
        for t in cell
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "t")
        {
            if let Some(txt) = t.text() {
                s.push_str(txt);
            }
        }
        return s;
    }

    let raw_val = cell
        .children()
        .find(|n| n.is_element() && n.tag_name().name() == "v")
        .and_then(|v| v.text())
        .unwrap_or_default();

    match cell_type {
        "s" => raw_val
            .trim()
            .parse::<usize>()
            .ok()
            .and_then(|idx| shared_strings.get(idx))
            .cloned()
            .unwrap_or_default(),
        "b" => {
            if raw_val.trim() == "1" {
                "TRUE".to_string()
            } else {
                "FALSE".to_string()
            }
        }
        _ => raw_val.to_string(),
    }
}

// ---------------------------------------------------------------------------
// PPTX (`ppt/slides/slide*.xml`)
// ---------------------------------------------------------------------------

fn parse_pptx(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    total_budget: &mut usize,
) -> io::Result<OfficeDocPreview> {
    let mut slide_parts: Vec<(usize, String)> = Vec::new();
    for idx in 0..archive.len() {
        if let Ok(file) = archive.by_index(idx) {
            let name = file.name().to_string();
            if let Some(num) = parse_pptx_slide_number(&name) {
                slide_parts.push((num, name));
            }
        }
    }
    slide_parts.sort_by_key(|(num, _)| *num);

    let total_slides = slide_parts.len();
    let mut slides = Vec::with_capacity(total_slides.min(MAX_PPTX_SLIDES));

    for (slide_num, part_name) in slide_parts.into_iter().take(MAX_PPTX_SLIDES) {
        let Some(xml) = read_zip_part_utf8(archive, &part_name, total_budget)? else {
            continue;
        };
        slides.push(parse_pptx_slide(slide_num, &xml)?);
    }

    Ok(OfficeDocPreview::Pptx {
        slides,
        total_slides,
    })
}

fn parse_pptx_slide_number(part_name: &str) -> Option<usize> {
    let rest = part_name.strip_prefix("ppt/slides/slide")?;
    let digits = rest.strip_suffix(".xml")?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<usize>().ok()
}

fn parse_pptx_slide(index: usize, xml: &str) -> io::Result<OfficeSlidePreview> {
    let doc = parse_xml_safe(xml)?;
    let mut title = String::new();
    let mut lines = Vec::new();

    for sp in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "sp")
    {
        let is_title_shape = sp.descendants().any(|n| {
            n.is_element()
                && n.tag_name().name() == "ph"
                && matches!(n.attribute("type"), Some("title" | "ctrTitle" | "subTitle"))
        });

        let mut shape_lines = Vec::new();
        for p in sp
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name() == "p")
        {
            let mut line = String::new();
            for t in p
                .descendants()
                .filter(|n| n.is_element() && n.tag_name().name() == "t")
            {
                if let Some(txt) = t.text() {
                    line.push_str(txt);
                }
            }
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                shape_lines.push(trimmed.to_string());
            }
        }

        if is_title_shape && title.is_empty() && !shape_lines.is_empty() {
            title = shape_lines.remove(0);
        }
        lines.extend(shape_lines);
    }

    if title.is_empty() && !lines.is_empty() {
        title = lines.remove(0);
    }

    Ok(OfficeSlidePreview {
        index,
        title,
        lines,
    })
}
