//! Pure-Rust text encoding detection (UTF-8 / UTF-16 / GB18030 / Shift-JIS), chunked large-file
//! streaming loader, lexical code syntax highlighter, and structured Markdown parser (`QL-P1-01`).

use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read};
use std::path::Path;

use encoding_rs::{GB18030, SHIFT_JIS, UTF_16BE, UTF_16LE};

use crate::model::path_ext::to_extended_win32_path;
use crate::model::{CodeTokenKind, HighlightedLine, HighlightedSpan, MarkdownBlock};
use crate::win_shell::cloud::is_online_only_path;

use super::core::language_hint_for_ext;

const CHUNK_READER_BUF_BYTES: usize = 64 * 1024;
const MAX_LINE_PREVIEW_BYTES: usize = 8 * 1024;
const MAX_MARKDOWN_BLOCKS: usize = 2_000;

/// Decodes a byte slice to UTF-8, trimming an incomplete trailing multi-byte sequence when
/// truncated at the preview boundary and falling back to automatic encoding detection otherwise.
#[must_use]
pub fn decode_utf8_safe_prefix(bytes: &[u8], truncated: bool) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return decode_utf8_body(rest, truncated);
    }
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        return detect_and_decode_text(bytes).0;
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(err) if truncated && err.error_len().is_none() => {
            std::str::from_utf8(&bytes[..err.valid_up_to()])
                .unwrap_or_default()
                .to_string()
        }
        Err(_) => detect_and_decode_text(bytes).0,
    }
}

fn decode_utf8_body(bytes: &[u8], truncated: bool) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(e) if truncated && e.error_len().is_none() => {
            std::str::from_utf8(&bytes[..e.valid_up_to()]).unwrap_or_default().to_string()
        }
        Err(_) => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// Automatically detects text encoding (UTF-8 BOM, UTF-16LE/BE BOM, valid UTF-8, or GB18030 vs
/// Shift-JIS heuristic fallback) and returns `(decoded_text, encoding_label)`.
#[must_use]
pub fn detect_and_decode_text(bytes: &[u8]) -> (String, &'static str) {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        let text = std::str::from_utf8(rest)
            .map_or_else(|_| String::from_utf8_lossy(rest).into_owned(), str::to_string);
        return (text, "UTF-8 BOM");
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return (UTF_16LE.decode(rest).0.into_owned(), "UTF-16 LE");
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return (UTF_16BE.decode(rest).0.into_owned(), "UTF-16 BE");
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return (s.to_string(), "UTF-8");
    }

    let (gbk_cow, _, gbk_err) = GB18030.decode(bytes);
    let (sjis_cow, _, sjis_err) = SHIFT_JIS.decode(bytes);
    if score_cjk_decoding(&sjis_cow, sjis_err, true) > score_cjk_decoding(&gbk_cow, gbk_err, false)
    {
        (sjis_cow.into_owned(), "Shift-JIS")
    } else {
        (gbk_cow.into_owned(), "GB18030")
    }
}

fn score_cjk_decoding(text: &str, had_errors: bool, is_sjis: bool) -> i64 {
    let mut score: i64 = if had_errors { -40 } else { 20 };
    let (mut kana, mut han) = (0i64, 0i64);
    for ch in text.chars().take(4_096) {
        match ch {
            '\u{FFFD}' => score -= 35,
            '\u{3040}'..='\u{309F}' | '\u{30A0}'..='\u{30FF}' => {
                kana += 1;
                score += if is_sjis { 8 } else { 2 };
            }
            '\u{4E00}'..='\u{9FFF}' => {
                han += 1;
                score += if is_sjis { 3 } else { 5 };
            }
            '\u{3000}'..='\u{303F}' | '\u{FF01}'..='\u{FF5E}' => score += 3,
            '\t' | '\n' | '\r' | ' '..='~' => score += 1,
            c if c.is_control() => score -= 12,
            _ => score -= 2,
        }
    }
    if is_sjis && kana > 0 {
        score += kana * 4;
    } else if !is_sjis && han > 0 && kana == 0 {
        score += 10;
    }
    score
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChunkEncoding {
    Utf8,
    Utf16Le,
    Utf16Be,
    Gbk,
    ShiftJis,
}

fn detect_chunk_encoding(sample: &[u8]) -> (ChunkEncoding, usize) {
    if sample.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return (ChunkEncoding::Utf8, 3);
    }
    if sample.starts_with(&[0xFF, 0xFE]) {
        return (ChunkEncoding::Utf16Le, 2);
    }
    if sample.starts_with(&[0xFE, 0xFF]) {
        return (ChunkEncoding::Utf16Be, 2);
    }
    if std::str::from_utf8(sample).is_ok() {
        return (ChunkEncoding::Utf8, 0);
    }
    if detect_and_decode_text(sample).1 == "Shift-JIS" {
        (ChunkEncoding::ShiftJis, 0)
    } else {
        (ChunkEncoding::Gbk, 0)
    }
}

fn decode_line_bytes(raw: &[u8], enc: ChunkEncoding) -> String {
    let trimmed = raw
        .strip_suffix(b"\r\n")
        .or_else(|| raw.strip_suffix(b"\n"))
        .unwrap_or(raw);
    match enc {
        ChunkEncoding::Utf8 => std::str::from_utf8(trimmed)
            .map_or_else(|_| String::from_utf8_lossy(trimmed).into_owned(), str::to_string),
        ChunkEncoding::Gbk => GB18030.decode(trimmed).0.into_owned(),
        ChunkEncoding::ShiftJis => SHIFT_JIS.decode(trimmed).0.into_owned(),
        ChunkEncoding::Utf16Le => UTF_16LE.decode(trimmed).0.into_owned(),
        ChunkEncoding::Utf16Be => UTF_16BE.decode(trimmed).0.into_owned(),
    }
}

/// Streams a large text or log file using a bounded 64 KiB buffered reader without loading the
/// entire file into memory, skips `start_line` lines (0-based), and returns up to `max_lines`
/// syntax-highlighted lines along with `(has_more, total_bytes)`.
pub fn load_text_chunk(
    path: &Path,
    start_line: usize,
    max_lines: usize,
) -> io::Result<(Vec<HighlightedLine>, bool, u64)> {
    let io_path = to_extended_win32_path(path);
    if is_online_only_path(&io_path) {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "cloud online-only placeholder; download required before reading text chunk",
        ));
    }
    let total_bytes = fs::metadata(&io_path)?.len();
    if max_lines == 0 || total_bytes == 0 {
        return Ok((Vec::new(), false, total_bytes));
    }

    let mut probe = [0u8; 4096];
    let probe_len = File::open(&io_path)?.read(&mut probe)?;
    let (enc, bom_len) = detect_chunk_encoding(&probe[..probe_len]);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let language = language_hint_for_ext(&ext);

    let mut file = File::open(&io_path)?;
    if bom_len > 0 {
        let mut skip = [0u8; 4];
        let _ = file.read(&mut skip[..bom_len])?;
    }
    if matches!(enc, ChunkEncoding::Utf16Le | ChunkEncoding::Utf16Be) {
        return load_utf16_chunk(file, enc, language, start_line, max_lines, total_bytes);
    }

    let mut reader = BufReader::with_capacity(CHUNK_READER_BUF_BYTES, file);
    let mut line_buf = Vec::with_capacity(256);
    let mut current_line = 0usize;
    let mut collected = Vec::with_capacity(max_lines.min(512));
    let mut has_more = false;

    loop {
        line_buf.clear();
        if read_bounded_line(&mut reader, &mut line_buf, MAX_LINE_PREVIEW_BYTES)? == 0 {
            break;
        }
        if current_line < start_line {
            current_line += 1;
            continue;
        }
        if collected.len() >= max_lines {
            has_more = true;
            break;
        }
        collected.push(decode_line_bytes(&line_buf, enc));
        current_line += 1;
    }

    let lines = if collected.is_empty() {
        Vec::new()
    } else {
        highlight_code_lines(&collected.join("\n"), language, start_line)
    };
    Ok((lines, has_more, total_bytes))
}

fn read_bounded_line<R: BufRead>(
    reader: &mut R,
    out: &mut Vec<u8>,
    max_line_bytes: usize,
) -> io::Result<usize> {
    let mut total = 0usize;
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Ok(total);
        }
        let found = available.iter().position(|&b| b == b'\n');
        let take_len = found.map_or(available.len(), |pos| pos + 1);
        let room = max_line_bytes.saturating_sub(out.len());
        if room > 0 {
            out.extend_from_slice(&available[..take_len.min(room)]);
        }
        reader.consume(take_len);
        total += take_len;
        if found.is_some() {
            return Ok(total);
        }
    }
}

fn load_utf16_chunk(
    file: File,
    enc: ChunkEncoding,
    language: &str,
    start_line: usize,
    max_lines: usize,
    total_bytes: u64,
) -> io::Result<(Vec<HighlightedLine>, bool, u64)> {
    let mut reader = BufReader::with_capacity(CHUNK_READER_BUF_BYTES, file);
    let mut buf = [0u8; 4096];
    let mut cur_line = Vec::with_capacity(256);
    let mut collected = Vec::with_capacity(max_lines.min(256));
    let (mut line_idx, mut has_more, mut leftover) = (0usize, false, None::<u8>);
    let is_le = enc == ChunkEncoding::Utf16Le;

    'outer: loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        for &byte in &buf[..n] {
            let Some(first) = leftover.take() else {
                leftover = Some(byte);
                continue;
            };
            let pair = [first, byte];
            let unit = if is_le { u16::from_le_bytes(pair) } else { u16::from_be_bytes(pair) };
            if unit == u16::from(b'\n') {
                if line_idx >= start_line {
                    if collected.len() >= max_lines {
                        has_more = true;
                        break 'outer;
                    }
                    let s = decode_line_bytes(&cur_line, enc);
                    collected.push(s.trim_end_matches('\r').to_string());
                }
                cur_line.clear();
                line_idx += 1;
            } else if cur_line.len() + 2 <= MAX_LINE_PREVIEW_BYTES {
                cur_line.extend_from_slice(&pair);
            }
        }
    }

    if !has_more && !cur_line.is_empty() && line_idx >= start_line {
        if collected.len() < max_lines {
            let s = decode_line_bytes(&cur_line, enc);
            collected.push(s.trim_end_matches('\r').to_string());
        } else {
            has_more = true;
        }
    }

    let lines = if collected.is_empty() {
        Vec::new()
    } else {
        highlight_code_lines(&collected.join("\n"), language, start_line)
    };
    Ok((lines, has_more, total_bytes))
}

/// Pure-Rust lexical syntax highlighter producing UTF-8 byte spans per numbered line (`QL-P1-01`).
/// `start_line` is a 0-based line offset; emitted `line_number` values are 1-based.
#[must_use]
pub fn highlight_code_lines(
    text: &str,
    language: &str,
    start_line: usize,
) -> Vec<HighlightedLine> {
    let lang = LangProfile::for_hint(language);
    let mut in_block_comment = false;
    text.split('\n')
        .enumerate()
        .map(|(idx, raw_line)| {
            let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
            let spans = tokenize_line(line, lang, &mut in_block_comment);
            HighlightedLine {
                line_number: start_line + idx + 1,
                text: line.to_string(),
                spans,
            }
        })
        .collect()
}

const FLAG_HASH_COMMENT: u8 = 1 << 0;
const FLAG_SLASH_COMMENT: u8 = 1 << 1;
const FLAG_BLOCK_COMMENT: u8 = 1 << 2;
const FLAG_DASH_COMMENT: u8 = 1 << 3;
const FLAG_SINGLE_QUOTE: u8 = 1 << 4;
const FLAG_BACKTICK: u8 = 1 << 5;
const FLAG_RUST_MACRO: u8 = 1 << 6;
const FLAG_C_PREPROC: u8 = 1 << 7;

#[derive(Debug, Clone, Copy)]
struct LangProfile {
    flags: u8,
    keywords: &'static [&'static str],
}

impl LangProfile {
    const fn new(flags: u8, keywords: &'static [&'static str]) -> Self {
        Self { flags, keywords }
    }

    const fn has(self, flag: u8) -> bool {
        (self.flags & flag) != 0
    }

    fn for_hint(hint: &str) -> Self {
        match hint {
            "rust" => Self::new(
                FLAG_SLASH_COMMENT | FLAG_BLOCK_COMMENT | FLAG_RUST_MACRO,
                RUST_KEYWORDS,
            ),
            "typescript" | "javascript" => Self::new(
                FLAG_SLASH_COMMENT | FLAG_BLOCK_COMMENT | FLAG_SINGLE_QUOTE | FLAG_BACKTICK,
                JS_TS_KEYWORDS,
            ),
            "python" => Self::new(FLAG_HASH_COMMENT | FLAG_SINGLE_QUOTE, PYTHON_KEYWORDS),
            "c" | "cpp" => Self::new(
                FLAG_SLASH_COMMENT | FLAG_BLOCK_COMMENT | FLAG_SINGLE_QUOTE | FLAG_C_PREPROC,
                C_FAMILY_KEYWORDS,
            ),
            "go" => Self::new(
                FLAG_SLASH_COMMENT | FLAG_BLOCK_COMMENT | FLAG_SINGLE_QUOTE | FLAG_BACKTICK,
                C_FAMILY_KEYWORDS,
            ),
            "csharp" | "java" | "kotlin" | "swift" | "shader" => Self::new(
                FLAG_SLASH_COMMENT | FLAG_BLOCK_COMMENT | FLAG_SINGLE_QUOTE,
                C_FAMILY_KEYWORDS,
            ),
            "json" => Self::new(0, JSON_KEYWORDS),
            "toml" | "yaml" => Self::new(FLAG_HASH_COMMENT | FLAG_SINGLE_QUOTE, CONFIG_KEYWORDS),
            "sql" => Self::new(
                FLAG_BLOCK_COMMENT | FLAG_DASH_COMMENT | FLAG_SINGLE_QUOTE | FLAG_BACKTICK,
                SQL_KEYWORDS,
            ),
            "shell" | "powershell" => {
                Self::new(FLAG_HASH_COMMENT | FLAG_SINGLE_QUOTE | FLAG_BACKTICK, SHELL_KEYWORDS)
            }
            "css" => Self::new(
                FLAG_SLASH_COMMENT | FLAG_BLOCK_COMMENT | FLAG_SINGLE_QUOTE,
                CSS_KEYWORDS,
            ),
            _ => Self::new(FLAG_SLASH_COMMENT | FLAG_BLOCK_COMMENT, &[]),
        }
    }
}

const RUST_KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while",
];
const JS_TS_KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "case", "catch", "class", "const", "continue", "default",
    "delete", "do", "else", "enum", "export", "extends", "false", "finally", "for", "from",
    "function", "if", "implements", "import", "in", "instanceof", "interface", "let", "new",
    "null", "of", "private", "protected", "public", "readonly", "return", "static", "super",
    "switch", "this", "throw", "true", "try", "type", "typeof", "undefined", "var", "void",
    "while", "yield",
];
const PYTHON_KEYWORDS: &[&str] = &[
    "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class", "continue",
    "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import",
    "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while",
    "with", "yield",
];
const C_FAMILY_KEYWORDS: &[&str] = &[
    "auto", "bool", "break", "case", "catch", "char", "class", "const", "continue", "default",
    "defer", "do", "double", "else", "enum", "extern", "false", "final", "float", "for", "func",
    "go", "goto", "if", "implements", "import", "inline", "int", "interface", "let", "long",
    "map", "namespace", "new", "nil", "null", "override", "package", "private", "protected",
    "public", "range", "return", "select", "short", "signed", "sizeof", "static", "struct",
    "switch", "template", "this", "throw", "true", "try", "type", "typedef", "typename", "uint",
    "union", "unsigned", "using", "var", "virtual", "void", "volatile", "while",
];
const JSON_KEYWORDS: &[&str] = &["true", "false", "null"];
const CONFIG_KEYWORDS: &[&str] = &["true", "false", "null", "yes", "no"];
const SQL_KEYWORDS: &[&str] = &[
    "SELECT", "FROM", "WHERE", "INSERT", "INTO", "VALUES", "UPDATE", "SET", "DELETE", "CREATE",
    "TABLE", "DROP", "ALTER", "JOIN", "LEFT", "RIGHT", "INNER", "OUTER", "ON", "GROUP", "BY",
    "ORDER", "LIMIT", "AS", "AND", "OR", "NOT", "NULL", "PRIMARY", "KEY", "INDEX", "DISTINCT",
    "select", "from", "where", "insert", "into", "values", "update", "set", "delete", "create",
    "table", "drop", "alter", "join", "left", "right", "inner", "outer", "on", "group", "by",
    "order", "limit", "as", "and", "or", "not", "null", "primary", "key", "index", "distinct",
];
const SHELL_KEYWORDS: &[&str] = &[
    "if", "then", "else", "elif", "fi", "for", "in", "do", "done", "while", "case", "esac",
    "function", "return", "export", "local", "param", "foreach", "switch", "try", "catch", "true",
    "false",
];
const CSS_KEYWORDS: &[&str] = &[
    "important", "from", "to", "auto", "none", "inherit", "initial", "flex", "grid", "block",
    "inline", "relative", "absolute", "fixed", "sticky",
];

fn tokenize_line(line: &str, lang: LangProfile, in_block_comment: &mut bool) -> Vec<HighlightedSpan> {
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut spans = Vec::new();

    while i < len {
        if *in_block_comment {
            let start = i;
            if let Some(rel) = line[i..].find("*/") {
                i += rel + 2;
                *in_block_comment = false;
            } else {
                i = len;
            }
            push_span(&mut spans, start, i, CodeTokenKind::Comment);
            continue;
        }
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if (lang.has(FLAG_SLASH_COMMENT) && b == b'/' && bytes.get(i + 1) == Some(&b'/'))
            || (lang.has(FLAG_HASH_COMMENT) && b == b'#')
            || (lang.has(FLAG_DASH_COMMENT) && b == b'-' && bytes.get(i + 1) == Some(&b'-'))
        {
            push_span(&mut spans, i, len, CodeTokenKind::Comment);
            break;
        }
        if lang.has(FLAG_BLOCK_COMMENT) && b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            let start = i;
            i += 2;
            if let Some(rel) = line[i..].find("*/") {
                i += rel + 2;
            } else {
                *in_block_comment = true;
                i = len;
            }
            push_span(&mut spans, start, i, CodeTokenKind::Comment);
            continue;
        }
        if lang.has(FLAG_C_PREPROC) && b == b'#' {
            let start = i;
            i += 1;
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            push_span(&mut spans, start, i, CodeTokenKind::Macro);
            continue;
        }
        if b == b'"'
            || (lang.has(FLAG_SINGLE_QUOTE) && b == b'\'')
            || (lang.has(FLAG_BACKTICK) && b == b'`')
        {
            let start = i;
            i = scan_string_token(bytes, i);
            push_span(&mut spans, start, i, CodeTokenKind::String);
            continue;
        }
        if b.is_ascii_digit() {
            let start = i;
            i = scan_number_token(bytes, i);
            push_span(&mut spans, start, i, CodeTokenKind::Number);
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            i += 1;
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let kind = classify_identifier(&line[start..i], bytes, i, lang);
            if kind == CodeTokenKind::Macro && bytes.get(i) == Some(&b'!') {
                i += 1;
            }
            push_span(&mut spans, start, i, kind);
            continue;
        }
        if b.is_ascii_punctuation() {
            push_span(&mut spans, i, i + 1, CodeTokenKind::Punctuation);
            i += 1;
            continue;
        }
        i += line[i..].chars().next().map_or(1, char::len_utf8);
    }
    spans
}

fn scan_string_token(bytes: &[u8], start: usize) -> usize {
    let quote = bytes[start];
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i += 2;
        } else if bytes[i] == quote {
            return i + 1;
        } else {
            i += 1;
        }
    }
    bytes.len()
}

fn scan_number_token(bytes: &[u8], mut i: usize) -> usize {
    if bytes[i] == b'0' && matches!(bytes.get(i + 1), Some(b'x' | b'X' | b'b' | b'B' | b'o' | b'O')) {
        i += 2;
        while i < bytes.len() && (bytes[i].is_ascii_hexdigit() || bytes[i] == b'_') {
            i += 1;
        }
        return i;
    }
    while i < bytes.len()
        && (bytes[i].is_ascii_digit()
            || bytes[i] == b'_'
            || (bytes[i] == b'.' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit)))
    {
        i += 1;
    }
    i
}

fn classify_identifier(ident: &str, bytes: &[u8], end: usize, lang: LangProfile) -> CodeTokenKind {
    if lang.has(FLAG_RUST_MACRO) && bytes.get(end) == Some(&b'!') {
        return CodeTokenKind::Macro;
    }
    if lang.keywords.contains(&ident) {
        return CodeTokenKind::Keyword;
    }
    if bytes.get(end) == Some(&b'(') {
        return CodeTokenKind::Function;
    }
    if is_type_name(ident) {
        return CodeTokenKind::TypeName;
    }
    CodeTokenKind::Plain
}

fn is_type_name(ident: &str) -> bool {
    if matches!(
        ident,
        "u8" | "u16" | "u32" | "u64" | "u128" | "usize" | "i8" | "i16" | "i32" | "i64" | "i128"
            | "isize" | "f32" | "f64" | "bool" | "str" | "char"
    ) {
        return true;
    }
    let mut chars = ident.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_uppercase())
        && chars.any(|c| c.is_ascii_lowercase())
}

fn push_span(spans: &mut Vec<HighlightedSpan>, start: usize, end: usize, kind: CodeTokenKind) {
    if start < end && kind != CodeTokenKind::Plain {
        spans.push(HighlightedSpan { start, end, kind });
    }
}

/// Pure-Rust Markdown parser producing structured `MarkdownBlock` nodes for headings, fenced code
/// blocks, tables, lists, blockquotes, images, horizontal rules, and paragraphs (`QL-P1-01`).
#[must_use]
pub fn parse_markdown_blocks(text: &str) -> Vec<MarkdownBlock> {
    let lines: Vec<&str> = text
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    let mut blocks = Vec::new();
    let mut i = 0usize;

    while i < lines.len() && blocks.len() < MAX_MARKDOWN_BLOCKS {
        let t = lines[i].trim();
        if t.is_empty() {
            i += 1;
        } else if let Some((fc, fl, language)) = parse_fence_open(t) {
            let (code, next) = collect_fenced_code(&lines, i + 1, fc, fl);
            blocks.push(MarkdownBlock::CodeBlock { language, code });
            i = next;
        } else if let Some((level, text)) = parse_atx_heading(t) {
            blocks.push(MarkdownBlock::Heading { level, text });
            i += 1;
        } else if is_horizontal_rule(t) {
            blocks.push(MarkdownBlock::HorizontalRule);
            i += 1;
        } else if let Some((alt, src)) = parse_standalone_image(t) {
            blocks.push(MarkdownBlock::Image { alt, src });
            i += 1;
        } else if t.starts_with('>') {
            let (quote, next) = collect_blockquote(&lines, i);
            blocks.push(MarkdownBlock::Quote(quote));
            i = next;
        } else if i + 1 < lines.len() && looks_like_table_row(t) && is_table_separator(lines[i + 1].trim()) {
            let (table, next) = collect_table(&lines, i);
            blocks.push(table);
            i = next;
        } else if let Some(item) = parse_list_item(t) {
            blocks.push(item);
            i += 1;
        } else {
            let (para, next) = collect_paragraph(&lines, i);
            blocks.push(MarkdownBlock::Paragraph(para));
            i = next;
        }
    }
    blocks
}

fn parse_fence_open(trimmed: &str) -> Option<(u8, usize, String)> {
    let first = *trimmed.as_bytes().first()?;
    if first != b'`' && first != b'~' { return None; }
    let count = trimmed.bytes().take_while(|&b| b == first).count();
    let rest = (count >= 3).then(|| trimmed[count..].trim())?;
    if first == b'`' && rest.contains('`') { return None; }
    Some((first, count, rest.split_whitespace().next().unwrap_or_default().to_string()))
}

fn collect_fenced_code(lines: &[&str], mut i: usize, fc: u8, fl: usize) -> (String, usize) {
    let mut code_lines = Vec::new();
    while i < lines.len() {
        let t = lines[i].trim();
        let close = t.bytes().take_while(|&b| b == fc).count();
        if close >= fl && t[close..].trim().is_empty() {
            i += 1;
            break;
        }
        code_lines.push(lines[i]);
        i += 1;
    }
    (code_lines.join("\n"), i)
}

fn parse_atx_heading(trimmed: &str) -> Option<(u8, String)> {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    let rest = (1..=6).contains(&hashes).then(|| trimmed.get(hashes..))??;
    if !rest.is_empty() && !rest.starts_with(' ') && !rest.starts_with('\t') { return None; }
    Some((hashes as u8, rest.trim().trim_end_matches('#').trim().to_string()))
}

fn is_horizontal_rule(trimmed: &str) -> bool {
    let non_space: Vec<u8> = trimmed.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    non_space.len() >= 3
        && matches!(non_space[0], b'-' | b'*' | b'_')
        && non_space.iter().all(|&b| b == non_space[0])
}

fn parse_standalone_image(trimmed: &str) -> Option<(String, String)> {
    let (alt, after_alt) = trimmed.strip_prefix("![")?.split_once("](")?;
    let src = after_alt.strip_suffix(')')?.trim();
    (!src.is_empty()).then(|| (alt.trim().to_string(), src.to_string()))
}

fn collect_blockquote(lines: &[&str], mut i: usize) -> (String, usize) {
    let mut parts = Vec::new();
    while i < lines.len() {
        let Some(rest) = lines[i].trim().strip_prefix('>') else { break };
        parts.push(rest.strip_prefix(' ').unwrap_or(rest));
        i += 1;
    }
    (parts.join("\n"), i)
}

fn looks_like_table_row(trimmed: &str) -> bool {
    trimmed.contains('|') && trimmed.split('|').count() >= 3
}

fn is_table_separator(trimmed: &str) -> bool {
    if !trimmed.contains('|') || !trimmed.contains('-') {
        return false;
    }
    let cells = split_table_cells(trimmed);
    !cells.is_empty()
        && cells
            .iter()
            .all(|c| !c.is_empty() && c.bytes().all(|b| matches!(b, b'-' | b':')))
}

fn split_table_cells(row: &str) -> Vec<String> {
    let inner = row.trim().strip_prefix('|').unwrap_or(row.trim());
    inner.strip_suffix('|').unwrap_or(inner).split('|').map(|c| c.trim().to_string()).collect()
}

fn collect_table(lines: &[&str], start: usize) -> (MarkdownBlock, usize) {
    let headers = split_table_cells(lines[start]);
    let mut rows = Vec::new();
    let mut i = start + 2;
    while i < lines.len() {
        let t = lines[i].trim();
        if t.is_empty() || !t.contains('|') {
            break;
        }
        rows.push(split_table_cells(t));
        i += 1;
    }
    (MarkdownBlock::Table { headers, rows }, i)
}

fn parse_list_item(trimmed: &str) -> Option<MarkdownBlock> {
    if let Some(rest) = trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
        .or_else(|| trimmed.strip_prefix("+ "))
    {
        return Some(MarkdownBlock::ListItem {
            ordered: false,
            index: 0,
            text: rest.trim().to_string(),
        });
    }
    let digit_end = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    if digit_end > 0
        && let Some(after) = trimmed.get(digit_end..)
        && let Some(rest) = after.strip_prefix(". ").or_else(|| after.strip_prefix(") "))
        && let Ok(index) = trimmed[..digit_end].parse::<usize>()
    {
        return Some(MarkdownBlock::ListItem {
            ordered: true,
            index,
            text: rest.trim().to_string(),
        });
    }
    None
}

fn collect_paragraph(lines: &[&str], mut i: usize) -> (String, usize) {
    let mut para = Vec::new();
    while i < lines.len() {
        let t = lines[i].trim();
        if t.is_empty()
            || parse_fence_open(t).is_some()
            || parse_atx_heading(t).is_some()
            || is_horizontal_rule(t)
            || parse_standalone_image(t).is_some()
            || t.starts_with('>')
            || parse_list_item(t).is_some()
            || (i + 1 < lines.len()
                && looks_like_table_row(t)
                && is_table_separator(lines[i + 1].trim()))
        {
            break;
        }
        para.push(t);
        i += 1;
    }
    (para.join(" "), i)
}
