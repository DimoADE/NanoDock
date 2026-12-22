//! Safe HTML-to-paragraph sanitizer for email bodies.
//!
//! Unconditionally strips `<script>`, `<style>`, `<head>`, HTML comments, and all `<img src=...>`
//! remote tracking images while preserving meaningful `alt` text and safe `https://` links.

/// Sanitized output of converting an HTML email body into structured reading paragraphs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SanitizedHtml {
    pub paragraphs: Vec<String>,
    pub links: Vec<(String, String)>,
}

/// Converts untrusted HTML into safe structured reading paragraphs and `https://` links,
/// unconditionally stripping all `<img src=...>` remote images while keeping meaningful `alt` text.
pub fn sanitize_html_to_paragraphs(html: &str) -> SanitizedHtml {
    let mut state = HtmlSanitizerState::default();
    let bytes = html.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'<'
            && let Some(next_i) = state.consume_tag(html, i)
        {
            i = next_i;
            continue;
        }
        let next_lt = html[i..].find('<').map_or(bytes.len(), |off| i + off);
        if state.skip_tag.is_none() {
            let decoded = decode_html_entities(&html[i..next_lt]);
            state.push_text(&decoded);
        }
        i = next_lt;
    }

    state.flush_paragraph();
    SanitizedHtml {
        paragraphs: state.paragraphs,
        links: state.links,
    }
}

#[derive(Default)]
struct HtmlSanitizerState {
    paragraphs: Vec<String>,
    links: Vec<(String, String)>,
    current: String,
    pending_prefix: Option<&'static str>,
    skip_tag: Option<&'static str>,
    active_href: Option<String>,
    active_link_label: String,
}

impl HtmlSanitizerState {
    fn consume_tag(&mut self, html: &str, start: usize) -> Option<usize> {
        let rest = &html[start..];
        if rest.starts_with("<!--") {
            let end = rest.find("-->").map_or(rest.len(), |off| off + 3);
            return Some(start + end);
        }
        let close = find_tag_close(rest)?;
        let raw_tag = rest[1..close].trim();
        let next_idx = start + close + 1;

        let is_closing = raw_tag.starts_with('/');
        let tag_body = raw_tag.trim_start_matches('/').trim_end_matches('/').trim();
        let tag_name: String = tag_body
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_ascii_lowercase();

        if let Some(skip) = self.skip_tag {
            if is_closing && tag_name == skip {
                self.skip_tag = None;
            }
            return Some(next_idx);
        }

        if !is_closing && matches!(tag_name.as_str(), "script" | "style" | "head") {
            self.skip_tag = match tag_name.as_str() {
                "script" => Some("script"),
                "style" => Some("style"),
                _ => Some("head"),
            };
            return Some(next_idx);
        }

        self.handle_tag(&tag_name, tag_body, is_closing);
        Some(next_idx)
    }

    fn handle_tag(&mut self, tag_name: &str, tag_body: &str, is_closing: bool) {
        match tag_name {
            // Unconditionally strip `<img src=...>` remote tracking pixels; keep meaningful `alt`.
            "img" if !is_closing => {
                if let Some(alt) = extract_html_attr(tag_body, "alt") {
                    let clean_alt = normalize_inline_ws(&decode_html_entities(&alt));
                    if is_meaningful_alt(&clean_alt) {
                        self.push_text(&format!(" {clean_alt} "));
                    }
                }
            }
            "a" if !is_closing => {
                if let Some(href) = extract_html_attr(tag_body, "href") {
                    let clean_href = decode_html_entities(&href).trim().to_owned();
                    if starts_with_ignore_ascii_case(&clean_href, "https://") {
                        self.active_href = Some(clean_href);
                        self.active_link_label.clear();
                    }
                }
            }
            "a" if is_closing => {
                if let Some(url) = self.active_href.take() {
                    let label = normalize_inline_ws(&self.active_link_label);
                    let final_label = if label.is_empty() { url.clone() } else { label };
                    push_unique_link(&mut self.links, final_label, url);
                }
                self.active_link_label.clear();
            }
            "li" if !is_closing => {
                self.flush_paragraph();
                self.pending_prefix = Some("• ");
            }
            "blockquote" if !is_closing => {
                self.flush_paragraph();
                self.pending_prefix = Some("> ");
            }
            "br" | "hr" | "p" | "div" | "tr" | "section" | "article" | "header" | "footer"
            | "ul" | "ol" | "table" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "li"
            | "blockquote" => {
                self.flush_paragraph();
            }
            _ => {}
        }
    }

    fn push_text(&mut self, text: &str) {
        if self.active_href.is_some() {
            self.active_link_label.push_str(text);
        }
        self.current.push_str(text);
    }

    fn flush_paragraph(&mut self) {
        let normalized = normalize_inline_ws(&self.current);
        self.current.clear();
        let prefix = self.pending_prefix.take();
        if normalized.is_empty() {
            return;
        }
        let line = match prefix {
            Some(p) => format!("{p}{normalized}"),
            None => normalized,
        };
        self.paragraphs.push(line);
    }
}

fn find_tag_close(s: &str) -> Option<usize> {
    let mut quote: Option<u8> = None;
    for (idx, b) in s.bytes().enumerate() {
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Some(idx),
            None => {}
        }
    }
    None
}

fn extract_html_attr(tag_body: &str, attr_name: &str) -> Option<String> {
    let bytes = tag_body.as_bytes();
    let mut i = 0;
    while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let key_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' {
            i += 1;
        }
        let key = &tag_body[key_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let value = if bytes[i] == b'"' || bytes[i] == b'\'' {
            let q = bytes[i];
            i += 1;
            let val_start = i;
            while i < bytes.len() && bytes[i] != q {
                i += 1;
            }
            let v = &tag_body[val_start..i];
            if i < bytes.len() {
                i += 1;
            }
            v
        } else {
            let val_start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            &tag_body[val_start..i]
        };
        if key.eq_ignore_ascii_case(attr_name) {
            return Some(value.to_owned());
        }
    }
    None
}

fn is_meaningful_alt(alt: &str) -> bool {
    if alt.is_empty() {
        return false;
    }
    let lower = alt.to_ascii_lowercase();
    !matches!(
        lower.as_str(),
        "pixel" | "spacer" | "1x1" | "tracking" | "tracker" | "beacon" | "transparent"
    )
}

fn decode_html_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';')
            && semi <= 10
        {
            let entity = &after[..semi];
            if let Some(decoded) = resolve_html_entity(entity) {
                out.push_str(&decoded);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

fn resolve_html_entity(entity: &str) -> Option<String> {
    match entity {
        "amp" => Some("&".to_owned()),
        "lt" => Some("<".to_owned()),
        "gt" => Some(">".to_owned()),
        "quot" => Some("\"".to_owned()),
        "apos" => Some("'".to_owned()),
        "nbsp" => Some(" ".to_owned()),
        other => {
            if let Some(hex) = other.strip_prefix("#x").or_else(|| other.strip_prefix("#X")) {
                u32::from_str_radix(hex, 16)
                    .ok()
                    .and_then(char::from_u32)
                    .map(|c| c.to_string())
            } else if let Some(dec) = other.strip_prefix('#') {
                dec.parse::<u32>()
                    .ok()
                    .and_then(char::from_u32)
                    .map(|c| c.to_string())
            } else {
                None
            }
        }
    }
}

pub(crate) fn collect_https_urls_from_text(text: &str, links: &mut Vec<(String, String)>) {
    let mut rest = text;
    while let Some(pos) = find_https_start(rest) {
        let after = &rest[pos..];
        let end = after
            .find(|c: char| {
                c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | ')' | ']' | '）' | '】')
            })
            .unwrap_or(after.len());
        let url = after[..end].trim_end_matches(['.', ',', ';', '!', '?']);
        if url.len() > "https://".len() {
            push_unique_link(links, url.to_owned(), url.to_owned());
        }
        rest = &after[end..];
    }
}

pub(crate) fn find_first_https_url(text: &str) -> Option<String> {
    let mut links = Vec::new();
    collect_https_urls_from_text(text, &mut links);
    links.into_iter().next().map(|(_, url)| url)
}

fn find_https_start(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let needle = b"https://";
    if bytes.len() < needle.len() {
        return None;
    }
    for i in 0..=bytes.len() - needle.len() {
        if bytes[i..i + needle.len()].eq_ignore_ascii_case(needle) {
            return Some(i);
        }
    }
    None
}

pub(crate) fn push_unique_link(links: &mut Vec<(String, String)>, label: String, url: String) {
    if !links.iter().any(|(_, existing)| existing == &url) {
        links.push((label, url));
    }
}

pub(crate) fn normalize_inline_ws(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_ws = true;
    for c in input.chars() {
        if c.is_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            out.push(c);
            prev_ws = false;
        }
    }
    out.trim_end().to_owned()
}

pub(crate) fn starts_with_ignore_ascii_case(s: &str, prefix: &str) -> bool {
    s.get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}
