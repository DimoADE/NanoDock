use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MoveFileExW};
use windows::core::HSTRING;

use crate::{Result, ShellWin32Error};

pub(crate) fn atomic_write_json_file(path: &Path, json: &str, fallback_name: &str) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| {
            ShellWin32Error::InvalidState(format!(
                "create store dir {}: {e}",
                parent.display()
            ))
        })?;
    }

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(fallback_name);
    static TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let seq = TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp_name = format!("{file_name}.tmp.{}.{seq}", std::process::id());
    let tmp_path = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(tmp_name),
        _ => PathBuf::from(tmp_name),
    };

    if let Err(e) = std::fs::write(&tmp_path, json) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(ShellWin32Error::InvalidState(format!(
            "write temp {}: {e}",
            tmp_path.display()
        )));
    }

    let wide_src = HSTRING::from(tmp_path.as_os_str());
    let wide_dst = HSTRING::from(path.as_os_str());
    if let Err(e) = unsafe { MoveFileExW(&wide_src, &wide_dst, MOVEFILE_REPLACE_EXISTING) } {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(ShellWin32Error::win32("MoveFileExW(atomic_write_json_file)", e));
    }

    Ok(())
}

#[derive(Debug, Default)]
struct PendingWrite {
    json: Option<String>,
    deadline: Option<Instant>,
    running: bool,
    scheduled: u64,
    written: u64,
    last_error: Option<ShellWin32Error>,
}

#[derive(Debug)]
struct WriterState {
    path: PathBuf,
    fallback_name: &'static str,
    pending: Mutex<PendingWrite>,
    changed: Condvar,
}

/// One pool task per burst. Transitions to idle under the same lock as enqueue.
#[derive(Debug)]
pub(crate) struct DebouncedJsonWriter {
    state: Arc<WriterState>,
    debounce: Duration,
}

impl DebouncedJsonWriter {
    pub(crate) fn new(path: PathBuf, fallback_name: &'static str, debounce: Duration) -> Self {
        Self {
            state: Arc::new(WriterState {
                path,
                fallback_name,
                pending: Mutex::default(),
                changed: Condvar::new(),
            }),
            debounce,
        }
    }

    pub(crate) fn schedule_write(&self, json: String) {
        let mut pending = self.state.pending.lock().unwrap_or_else(|e| e.into_inner());
        // A flush already waiting on this batch must not be postponed by later writes.
        if pending.json.is_none() || pending.deadline.is_some() {
            pending.deadline = Some(Instant::now() + self.debounce);
        }
        pending.json = Some(json);
        pending.scheduled += 1;
        if !pending.running {
            pending.running = true;
            drop(pending);
            let state = Arc::clone(&self.state);
            windows_threading::submit(move || state.drain());
        }
    }

    pub(crate) fn save_now(&self, json: String) -> Result<()> {
        self.schedule_write(json);
        self.flush()
    }

    pub(crate) fn flush(&self) -> Result<()> {
        let mut pending = self.state.pending.lock().unwrap_or_else(|e| e.into_inner());
        let target = pending.scheduled;
        pending.deadline = None;
        self.state.changed.notify_all();
        while pending.written < target {
            pending = self.state.changed.wait(pending).unwrap_or_else(|e| e.into_inner());
        }
        pending.last_error.clone().map_or(Ok(()), Err)
    }

    pub(crate) fn has_pending_write(&self) -> bool {
        let pending = self.state.pending.lock().unwrap_or_else(|e| e.into_inner());
        pending.json.is_some() || pending.written < pending.scheduled
    }

    pub(crate) fn last_error(&self) -> Option<ShellWin32Error> {
        let pending = self.state.pending.lock().unwrap_or_else(|e| e.into_inner());
        pending.last_error.clone()
    }
}

impl WriterState {
    fn drain(&self) {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        while pending.json.is_some() {
            if let Some(deadline) = pending.deadline {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if !remaining.is_zero() {
                    (pending, _) = self.changed.wait_timeout(pending, remaining)
                        .unwrap_or_else(|e| e.into_inner());
                    continue;
                }
            }
            let json = pending.json.take().expect("pending payload");
            let generation = pending.scheduled;
            drop(pending);
            let result = atomic_write_json_file(&self.path, &json, self.fallback_name);
            pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            pending.written = generation;
            pending.last_error = result.err();
            self.changed.notify_all();
        }
        pending.running = false;
    }
}

impl Drop for DebouncedJsonWriter {
    fn drop(&mut self) {
        if crate::is_process_shutting_down() {
            // Windows may already have stopped pool threads during process teardown.
            if let Ok(mut pending) = self.state.pending.try_lock()
                && let Some(json) = pending.json.take()
            {
                let _ = atomic_write_json_file(&self.state.path, &json, self.state.fallback_name);
            }
        } else {
            let _ = self.flush();
        }
    }
}

pub(crate) fn json_escape_str(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write as _;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

pub(super) struct JsonCursor<'a> {
    input: &'a str,
    bytes: &'a [u8],
    pub(super) pos: usize,
}

impl<'a> JsonCursor<'a> {
    pub(super) fn new(input: &'a str) -> Self {
        Self {
            input,
            bytes: input.as_bytes(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    pub(super) fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.bytes.get(self.pos).copied()
    }

    pub(super) fn expect_byte(&mut self, expected: u8) -> Result<()> {
        self.skip_ws();
        match self.bytes.get(self.pos).copied() {
            Some(b) if b == expected => {
                self.pos += 1;
                Ok(())
            }
            other => Err(ShellWin32Error::InvalidState(format!(
                "JSON syntax error at byte {}: expected '{}', got {:?}",
                self.pos, expected as char, other
            ))),
        }
    }

    pub(super) fn parse_string(&mut self) -> Result<String> {
        self.expect_byte(b'"')?;
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let seg_start = self.pos;
            while self.pos < self.bytes.len() {
                let b = self.bytes[self.pos];
                if b == b'"' || b == b'\\' {
                    break;
                }
                self.pos += 1;
            }
            if self.pos >= self.bytes.len() {
                return Err(ShellWin32Error::InvalidState(
                    "unterminated JSON string".into(),
                ));
            }
            let seg_end = self.pos;
            let delim = self.bytes[self.pos];
            self.pos += 1;
            if delim == b'"' {
                if out.is_empty() {
                    return Ok(self.input[seg_start..seg_end].to_owned());
                }
                if seg_end > seg_start {
                    out.push_str(&self.input[seg_start..seg_end]);
                }
                return Ok(out);
            }
            // delim == b'\\'
            if seg_end > seg_start {
                out.push_str(&self.input[seg_start..seg_end]);
            }
            if self.pos >= self.bytes.len() {
                return Err(ShellWin32Error::InvalidState(
                    "unexpected EOF in JSON string escape".into(),
                ));
            }
            let esc = self.bytes[self.pos];
            self.pos += 1;
            match esc {
                b'"' => out.push('"'),
                b'\\' => out.push('\\'),
                b'/' => out.push('/'),
                b'b' => out.push('\u{08}'),
                b'f' => out.push('\u{0C}'),
                b'n' => out.push('\n'),
                b'r' => out.push('\r'),
                b't' => out.push('\t'),
                b'u' => {
                    let code = self.parse_hex4()?;
                    if (0xD800..=0xDBFF).contains(&code) {
                        // UTF-16 surrogate pair
                        if self.pos + 2 <= self.bytes.len()
                            && self.bytes[self.pos] == b'\\'
                            && self.bytes[self.pos + 1] == b'u'
                        {
                            self.pos += 2;
                            let low = self.parse_hex4()?;
                            if (0xDC00..=0xDFFF).contains(&low) {
                                let combined = 0x10000
                                    + (((code as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                                if let Some(ch) = char::from_u32(combined) {
                                    out.push(ch);
                                    continue;
                                }
                            }
                        }
                        return Err(ShellWin32Error::InvalidState(
                            "invalid UTF-16 surrogate in JSON".into(),
                        ));
                    }
                    if let Some(ch) = char::from_u32(code as u32) {
                        out.push(ch);
                    }
                }
                other => {
                    return Err(ShellWin32Error::InvalidState(format!(
                        "unsupported JSON escape '\\{}'",
                        other as char
                    )));
                }
            }
        }
        Err(ShellWin32Error::InvalidState(
            "unterminated JSON string".into(),
        ))
    }

    fn parse_hex4(&mut self) -> Result<u16> {
        if self.pos + 4 > self.bytes.len() {
            return Err(ShellWin32Error::InvalidState(
                "truncated \\uXXXX escape in JSON".into(),
            ));
        }
        let hex = std::str::from_utf8(&self.bytes[self.pos..self.pos + 4])
            .map_err(|_| ShellWin32Error::InvalidState("invalid hex in \\uXXXX".into()))?;
        self.pos += 4;
        u16::from_str_radix(hex, 16)
            .map_err(|_| ShellWin32Error::InvalidState(format!("invalid hex '{hex}'")))
    }

    pub(super) fn parse_optional_string(&mut self) -> Result<Option<String>> {
        self.skip_ws();
        if self.bytes[self.pos..].starts_with(b"null") {
            self.pos += 4;
            Ok(None)
        } else {
            self.parse_string().map(Some)
        }
    }

    pub(super) fn skip_unknown_value(&mut self) -> Result<()> {
        match self.peek() {
            Some(b'"') => {
                let _ = self.parse_string()?;
                Ok(())
            }
            Some(b'{') => {
                self.pos += 1;
                if self.peek() == Some(b'}') {
                    self.pos += 1;
                    return Ok(());
                }
                loop {
                    let _ = self.parse_string()?;
                    self.expect_byte(b':')?;
                    self.skip_unknown_value()?;
                    match self.peek() {
                        Some(b',') => self.pos += 1,
                        Some(b'}') => {
                            self.pos += 1;
                            return Ok(());
                        }
                        _ => {
                            return Err(ShellWin32Error::InvalidState(
                                "malformed JSON object".into(),
                            ));
                        }
                    }
                }
            }
            Some(b'[') => {
                self.pos += 1;
                if self.peek() == Some(b']') {
                    self.pos += 1;
                    return Ok(());
                }
                loop {
                    self.skip_unknown_value()?;
                    match self.peek() {
                        Some(b',') => self.pos += 1,
                        Some(b']') => {
                            self.pos += 1;
                            return Ok(());
                        }
                        _ => {
                            return Err(ShellWin32Error::InvalidState(
                                "malformed JSON array".into(),
                            ));
                        }
                    }
                }
            }
            Some(_) => {
                while self.pos < self.bytes.len()
                    && !matches!(self.bytes[self.pos], b',' | b'}' | b']')
                    && !self.bytes[self.pos].is_ascii_whitespace()
                {
                    self.pos += 1;
                }
                Ok(())
            }
            None => Err(ShellWin32Error::InvalidState("unexpected EOF in JSON".into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_string_handles_plain_utf8_escapes_and_surrogate_pairs() {
        let mut plain = JsonCursor::new(r#""Hello 世界 🚀""#);
        assert_eq!(plain.parse_string().unwrap(), "Hello 世界 🚀");

        let mut escapes = JsonCursor::new(r#""a\"b\\c\/d\be\ff\ng\rh\ti\u0041\uD83D\uDE80z""#);
        assert_eq!(
            escapes.parse_string().unwrap(),
            "a\"b\\c/d\u{08}e\u{0C}f\ng\rh\tiA🚀z"
        );

        let mut bad_surrogate = JsonCursor::new(r#""\uD83D""#);
        assert!(bad_surrogate.parse_string().is_err());

        let mut unterminated = JsonCursor::new(r#""unterminated"#);
        assert!(unterminated.parse_string().is_err());

        // Large UTF-8 string should parse linearly in O(N).
        let payload = "中文🎉abc".repeat(4096);
        let mut encoded = String::with_capacity(payload.len() + 2);
        json_escape_str(&payload, &mut encoded);
        let mut big = JsonCursor::new(&encoded);
        assert_eq!(big.parse_string().unwrap(), payload);
    }
}
