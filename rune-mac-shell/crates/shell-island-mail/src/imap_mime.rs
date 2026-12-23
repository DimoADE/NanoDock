//! Lightweight RFC 3501 `BODYSTRUCTURE` S-expression selector and segmented RFC822 assembler.
//!
//! Allows the IMAP client to download only `text/plain`, `text/html`, `text/calendar`, and
//! `application/ics` parts while skipping large binary attachments (images, PDFs, archives).

const MAX_SELECTED_PARTS: usize = 8;
const SEGMENT_BOUNDARY: &str = "NanoDockSegmentedMailBoundary7F2A";

/// A single lightweight MIME part selected from `BODYSTRUCTURE`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PartTarget {
    /// IMAP section path, e.g. `"1"`, `"1.1"`, `"1.2"`, `"3"`.
    pub(crate) section: String,
    /// Whether this part resides inside a `multipart/*` container and requires `{section}.MIME`.
    pub(crate) needs_mime_header: bool,
    /// Reported encoded byte size from `BODYSTRUCTURE`, if present.
    pub(crate) octets: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Sexp {
    Atom(String),
    Str(String),
    List(Vec<Sexp>),
}

/// Extracts and parses `BODYSTRUCTURE (...)` from an untagged IMAP `FETCH` line, returning only
/// lightweight text / HTML / calendar parts (up to `MAX_SELECTED_PARTS`).
pub(crate) fn select_lightweight_parts(fetch_line: &str) -> Option<Vec<PartTarget>> {
    let slice = extract_bodystructure_slice(fetch_line)?;
    let mut cursor = SexpCursor::new(slice);
    let root = cursor.parse_sexp()?;
    let mut targets = Vec::new();
    let mut path = Vec::new();
    collect_targets(&root, &mut path, false, &mut targets);
    Some(targets)
}

/// Reassembles fetched top-level headers and lightweight MIME parts into a valid RFC822 message
/// consumable by [`crate::parser::parse_rfc822_message`].
pub(crate) fn assemble_segmented_rfc822(
    top_header: &[u8],
    parts: &[(Vec<u8>, Vec<u8>)],
) -> Vec<u8> {
    if parts.is_empty() {
        return top_header.to_vec();
    }

    // Single-part message: keep original top-level headers verbatim and append body.
    if parts.len() == 1 && parts[0].0.is_empty() {
        let mut out = Vec::with_capacity(top_header.len() + parts[0].1.len() + 4);
        out.extend_from_slice(top_header);
        ensure_header_terminator(&mut out);
        out.extend_from_slice(&parts[0].1);
        return out;
    }

    // Multipart message: preserve non-MIME envelope headers and wrap fetched parts in a clean
    // `multipart/mixed` container with our deterministic boundary.
    let mut out = Vec::with_capacity(top_header.len() + 256);
    append_envelope_headers(top_header, &mut out);
    out.extend_from_slice(
        format!("Content-Type: multipart/mixed; boundary=\"{SEGMENT_BOUNDARY}\"\r\n\r\n")
            .as_bytes(),
    );
    for (mime_header, body) in parts {
        out.extend_from_slice(format!("--{SEGMENT_BOUNDARY}\r\n").as_bytes());
        if mime_header.is_empty() {
            out.extend_from_slice(b"Content-Type: text/plain; charset=UTF-8\r\n\r\n");
        } else {
            out.extend_from_slice(mime_header);
            ensure_header_terminator(&mut out);
        }
        out.extend_from_slice(body);
        if !body.ends_with(b"\r\n") {
            out.extend_from_slice(b"\r\n");
        }
    }
    out.extend_from_slice(format!("--{SEGMENT_BOUNDARY}--\r\n").as_bytes());
    out
}

/// Combines `BODY[HEADER]` and `BODY[TEXT]` (used for size-bounded fallback fetches).
pub(crate) fn combine_header_and_text(header: &[u8], text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(header.len() + text.len() + 4);
    out.extend_from_slice(header);
    ensure_header_terminator(&mut out);
    out.extend_from_slice(text);
    out
}

fn ensure_header_terminator(buf: &mut Vec<u8>) {
    if buf.ends_with(b"\r\n\r\n") || buf.ends_with(b"\n\n") {
        return;
    }
    if buf.ends_with(b"\r\n") {
        buf.extend_from_slice(b"\r\n");
    } else if buf.ends_with(b"\n") {
        buf.push(b'\n');
    } else {
        buf.extend_from_slice(b"\r\n\r\n");
    }
}

fn append_envelope_headers(top_header: &[u8], out: &mut Vec<u8>) {
    let text = String::from_utf8_lossy(top_header);
    let mut skipping = false;
    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty() {
            break;
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            if !skipping {
                out.extend_from_slice(line.as_bytes());
                out.extend_from_slice(b"\r\n");
            }
            continue;
        }
        let header_name = line.split_once(':').map_or("", |(k, _)| k.trim());
        skipping = header_name.eq_ignore_ascii_case("content-type")
            || header_name.eq_ignore_ascii_case("content-transfer-encoding");
        if !skipping {
            out.extend_from_slice(line.as_bytes());
            out.extend_from_slice(b"\r\n");
        }
    }
}

fn extract_bodystructure_slice(line: &str) -> Option<&str> {
    let upper = line.to_ascii_uppercase();
    let keyword_pos = upper.find("BODYSTRUCTURE")?;
    let after_kw = &line[keyword_pos + "BODYSTRUCTURE".len()..];
    let open_rel = after_kw.find('(')?;
    let start = keyword_pos + "BODYSTRUCTURE".len() + open_rel;

    let bytes = line.as_bytes();
    let mut depth = 0usize;
    let mut in_quotes = false;
    let mut escaped = false;
    for (offset, &b) in bytes[start..].iter().enumerate() {
        if in_quotes {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_quotes = false;
            }
            continue;
        }
        match b {
            b'"' => in_quotes = true,
            b'(' => depth += 1,
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(&line[start..=start + offset]);
                }
            }
            _ => {}
        }
    }
    None
}

fn collect_targets(
    node: &Sexp,
    path: &mut Vec<u32>,
    inside_multipart: bool,
    out: &mut Vec<PartTarget>,
) {
    if out.len() >= MAX_SELECTED_PARTS {
        return;
    }
    let Sexp::List(items) = node else {
        return;
    };
    if items.is_empty() {
        return;
    }

    // Multipart body: leading list elements are child parts (1-indexed), followed by subtype string.
    if matches!(items.first(), Some(Sexp::List(_))) {
        let mut child_idx = 0u32;
        for item in items {
            if !matches!(item, Sexp::List(_)) {
                break;
            }
            child_idx += 1;
            path.push(child_idx);
            collect_targets(item, path, true, out);
            path.pop();
            if out.len() >= MAX_SELECTED_PARTS {
                break;
            }
        }
        return;
    }

    // Single-part body: ("TYPE" "SUBTYPE" params id desc encoding octets ...)
    let (Some(Sexp::Str(ty)), Some(Sexp::Str(subtype))) = (items.first(), items.get(1)) else {
        return;
    };
    let is_lightweight_text = ty.eq_ignore_ascii_case("text")
        && (subtype.eq_ignore_ascii_case("plain")
            || subtype.eq_ignore_ascii_case("html")
            || subtype.eq_ignore_ascii_case("calendar"));
    let is_ics_attachment =
        ty.eq_ignore_ascii_case("application") && subtype.eq_ignore_ascii_case("ics");

    if !is_lightweight_text && !is_ics_attachment {
        return;
    }

    let octets = match items.get(6) {
        Some(Sexp::Atom(raw)) => raw.parse::<usize>().ok(),
        _ => None,
    };
    let section = if path.is_empty() {
        "1".to_owned()
    } else {
        path.iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(".")
    };
    out.push(PartTarget {
        section,
        needs_mime_header: inside_multipart,
        octets,
    });
}

struct SexpCursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> SexpCursor<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            bytes: src.as_bytes(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if b.is_ascii_whitespace() {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_sexp(&mut self) -> Option<Sexp> {
        self.skip_ws();
        match *self.bytes.get(self.pos)? {
            b'(' => self.parse_list(),
            b'"' => self.parse_quoted(),
            _ => self.parse_atom(),
        }
    }

    fn parse_list(&mut self) -> Option<Sexp> {
        self.pos += 1; // skip '('
        let mut items = Vec::new();
        loop {
            self.skip_ws();
            match self.bytes.get(self.pos) {
                Some(b')') => {
                    self.pos += 1;
                    return Some(Sexp::List(items));
                }
                Some(_) => items.push(self.parse_sexp()?),
                None => return None,
            }
        }
    }

    fn parse_quoted(&mut self) -> Option<Sexp> {
        self.pos += 1; // skip '"'
        let mut out = String::new();
        while let Some(&b) = self.bytes.get(self.pos) {
            self.pos += 1;
            if b == b'"' {
                return Some(Sexp::Str(out));
            }
            if b == b'\\' {
                let esc = *self.bytes.get(self.pos)?;
                self.pos += 1;
                out.push(esc as char);
            } else {
                out.push(b as char);
            }
        }
        None
    }

    fn parse_atom(&mut self) -> Option<Sexp> {
        let start = self.pos;
        while let Some(&b) = self.bytes.get(self.pos) {
            if b.is_ascii_whitespace() || b == b'(' || b == b')' || b == b'"' {
                break;
            }
            self.pos += 1;
        }
        if self.pos == start {
            return None;
        }
        let atom = std::str::from_utf8(&self.bytes[start..self.pos])
            .ok()?
            .to_owned();
        Some(Sexp::Atom(atom))
    }
}
