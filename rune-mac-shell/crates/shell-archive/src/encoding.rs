//! Legacy archive filename codepage detection and zero-I/O in-place redecoding.

use encoding_rs::{BIG5, EUC_KR, Encoding, GBK, SHIFT_JIS, WINDOWS_1252};

use crate::model::{ArchiveEntry, ArchiveIndex, Codepage};

const INFOZIP_UNICODE_PATH_TAG: u16 = 0x7075;

/// Extracts the Info-ZIP Unicode Path extra field (`0x7075`) UTF-8 filename when present.
#[must_use]
pub fn extract_infozip_unicode_path(extra: &[u8]) -> Option<String> {
    let mut offset = 0usize;
    while offset + 4 <= extra.len() {
        let tag = u16::from_le_bytes([extra[offset], extra[offset + 1]]);
        let len = usize::from(u16::from_le_bytes([extra[offset + 2], extra[offset + 3]]));
        offset += 4;
        if offset + len > extra.len() {
            break;
        }
        let data = &extra[offset..offset + len];
        offset += len;
        if tag == INFOZIP_UNICODE_PATH_TAG
            && data.len() >= 5
            && data[0] == 1
            && let Ok(name) = std::str::from_utf8(&data[5..])
            && !name.is_empty()
        {
            return Some(name.to_string());
        }
    }
    None
}

/// Decodes raw filename bytes under the selected [`Codepage`].
#[must_use]
pub fn decode_name_bytes(raw: &[u8], codepage: Codepage) -> String {
    match codepage {
        Codepage::Auto | Codepage::Utf8 => String::from_utf8_lossy(raw).into_owned(),
        Codepage::Gbk => GBK.decode(raw).0.into_owned(),
        Codepage::Big5 => BIG5.decode(raw).0.into_owned(),
        Codepage::ShiftJis => SHIFT_JIS.decode(raw).0.into_owned(),
        Codepage::EucKr => EUC_KR.decode(raw).0.into_owned(),
        Codepage::Windows1252 => WINDOWS_1252.decode(raw).0.into_owned(),
    }
}

/// Detects the most likely codepage across all archive entries using `encoding_rs`.
///
/// Honors explicit UTF-8 flags (`name_is_utf8`), strict UTF-8 validity, and weighted script/locale
/// scoring across GBK, Big5, Shift-JIS, EUC-KR, and Windows-1252.
#[must_use]
pub fn detect_codepage(entries: &[ArchiveEntry], preferred_locale: &str) -> Codepage {
    let candidates: Vec<&[u8]> = entries
        .iter()
        .filter(|e| !e.name_is_utf8 && !e.raw_name_bytes.is_empty())
        .map(|e| e.raw_name_bytes.as_slice())
        .filter(|raw| raw.iter().any(|&b| b >= 0x80))
        .collect();

    if candidates.is_empty() {
        return Codepage::Utf8;
    }
    if candidates.iter().all(|raw| std::str::from_utf8(raw).is_ok()) {
        return Codepage::Utf8;
    }

    let locale_pref = locale_preferred_codepage(preferred_locale);
    let encodings: [(Codepage, &'static Encoding); 5] = [
        (Codepage::Gbk, GBK),
        (Codepage::Big5, BIG5),
        (Codepage::ShiftJis, SHIFT_JIS),
        (Codepage::EucKr, EUC_KR),
        (Codepage::Windows1252, WINDOWS_1252),
    ];

    let mut best = Codepage::Gbk;
    let mut best_score = i64::MIN;

    for (cp, enc) in encodings {
        let mut score = score_encoding(&candidates, cp, enc);
        if cp == locale_pref {
            score += 12;
        }
        if score > best_score {
            best_score = score;
            best = cp;
        }
    }
    best
}

/// Re-decodes every entry path in `index` in memory from `raw_name_bytes` with zero disk I/O.
pub fn redecode_index(index: &mut ArchiveIndex, codepage: Codepage) {
    let effective = if codepage == Codepage::Auto {
        index.detected_codepage
    } else {
        codepage
    };
    index.active_codepage = codepage;

    for entry in &mut index.entries {
        if entry.raw_name_bytes.is_empty() {
            continue;
        }
        let target_cp = if codepage == Codepage::Auto && entry.name_is_utf8 {
            Codepage::Utf8
        } else {
            effective
        };
        let decoded = decode_name_bytes(&entry.raw_name_bytes, target_cp);
        entry.path = normalize_decoded_path(&decoded);
    }
}

/// Normalizes archive entry path separators to `/` without leading/trailing slashes.
#[must_use]
pub fn normalize_decoded_path(raw: &str) -> String {
    let replaced = raw.replace('\\', "/");
    replaced.trim_matches('/').to_string()
}

fn locale_preferred_codepage(locale: &str) -> Codepage {
    let lower = locale.to_ascii_lowercase().replace('_', "-");
    if lower.starts_with("zh-tw") || lower.starts_with("zh-hk") || lower.starts_with("zh-mo") {
        Codepage::Big5
    } else if lower.starts_with("zh") {
        Codepage::Gbk
    } else if lower.starts_with("ja") {
        Codepage::ShiftJis
    } else if lower.starts_with("ko") {
        Codepage::EucKr
    } else {
        Codepage::Windows1252
    }
}

fn score_encoding(samples: &[&[u8]], cp: Codepage, enc: &'static Encoding) -> i64 {
    let mut total = 0i64;
    for raw in samples {
        let (decoded, had_errors) = enc.decode_without_bom_handling(raw);
        if had_errors {
            total -= 80;
        }
        total += score_decoded_text(&decoded, cp);
        total += score_byte_patterns(raw, cp);
    }
    total
}

fn score_byte_patterns(raw: &[u8], cp: Codepage) -> i64 {
    match cp {
        Codepage::Windows1252 => score_win1252_byte_sanity(raw),
        Codepage::ShiftJis => score_shift_jis_bytes(raw),
        Codepage::EucKr => score_euc_kr_bytes(raw),
        _ => 0,
    }
}

fn score_shift_jis_bytes(raw: &[u8]) -> i64 {
    let mut bonus = 0i64;
    let mut i = 0usize;
    while i + 1 < raw.len() {
        let b0 = raw[i];
        let b1 = raw[i + 1];
        if (b0 == 0x82 && (0x9F..=0xF1).contains(&b1))
            || (b0 == 0x83 && (0x40..=0x96).contains(&b1) && b1 != 0x7F)
        {
            bonus += 10;
            i += 2;
            continue;
        }
        if (0x81..=0x9F).contains(&b0) || (0xE0..=0xEF).contains(&b0) {
            i += 2;
        } else {
            i += 1;
        }
    }
    bonus
}

fn score_euc_kr_bytes(raw: &[u8]) -> i64 {
    // Standard EUC-KR (KS X 1001) exclusively uses 0xA1..=0xFE pairs.
    // CP949 extension pairs (lead 0x81..=0xA0 or trail < 0xA1) heavily overlap Shift-JIS Kana/Kanji
    // and GBK, so penalize non-KS-X-1001 pairs to prevent false positives on Japanese/Chinese names.
    let mut adj = 0i64;
    let mut i = 0usize;
    while i < raw.len() {
        let b0 = raw[i];
        if b0 < 0x80 {
            i += 1;
            continue;
        }
        if i + 1 >= raw.len() {
            adj -= 20;
            break;
        }
        let b1 = raw[i + 1];
        if b0 < 0xA1 || b1 < 0xA1 {
            adj -= 16;
        }
        i += 2;
    }
    adj
}

fn score_decoded_text(text: &str, cp: Codepage) -> i64 {
    let mut score = 0i64;
    for ch in text.chars() {
        let code = ch as u32;
        if ch == '\u{FFFD}' {
            score -= 40;
            continue;
        }
        if code < 0x80 {
            continue;
        }
        score += match cp {
            Codepage::Gbk | Codepage::Big5 => score_han_char(ch),
            Codepage::ShiftJis => score_shift_jis_char(ch),
            Codepage::EucKr => score_euc_kr_char(ch),
            Codepage::Windows1252 => score_win1252_char(ch),
            Codepage::Auto | Codepage::Utf8 => 0,
        };
    }
    score
}

fn score_han_char(ch: char) -> i64 {
    match ch {
        '\u{4E00}'..='\u{9FFF}' => 10,
        '\u{3000}'..='\u{303F}' | '\u{FF01}'..='\u{FF5E}' => 4,
        '\u{3400}'..='\u{4DBF}' => 2,
        '\u{E000}'..='\u{F8FF}' | '\u{2500}'..='\u{259F}' => -10,
        _ => -2,
    }
}

fn score_shift_jis_char(ch: char) -> i64 {
    match ch {
        '\u{3040}'..='\u{309F}' | '\u{30A0}'..='\u{30FF}' => 16,
        '\u{4E00}'..='\u{9FFF}' => 9,
        '\u{FF65}'..='\u{FF9F}' => 3,
        '\u{3000}'..='\u{303F}' | '\u{FF01}'..='\u{FF5E}' => 4,
        '\u{E000}'..='\u{F8FF}' | '\u{2500}'..='\u{259F}' => -10,
        _ => -3,
    }
}

fn score_euc_kr_char(ch: char) -> i64 {
    match ch {
        '\u{AC00}'..='\u{D7A3}' => 10,
        '\u{3131}'..='\u{318E}' => 6,
        '\u{4E00}'..='\u{9FFF}' => 4,
        '\u{3000}'..='\u{303F}' | '\u{FF01}'..='\u{FF5E}' => 3,
        '\u{E000}'..='\u{F8FF}' | '\u{2500}'..='\u{259F}' => -10,
        _ => -3,
    }
}

fn score_win1252_char(ch: char) -> i64 {
    match ch {
        '\u{00C0}'..='\u{00D6}' | '\u{00D8}'..='\u{00F6}' | '\u{00F8}'..='\u{00FF}' => 3,
        '\u{20AC}' | '\u{2013}' | '\u{2014}' | '\u{2018}'..='\u{201E}' => 1,
        '\u{0080}'..='\u{009F}' => -12,
        _ => -4,
    }
}

fn score_win1252_byte_sanity(raw: &[u8]) -> i64 {
    // Double-byte CJK streams produce long runs of consecutive high bytes (>= 0x80),
    // whereas real Windows-1252 filenames have isolated accented letters mixed with ASCII.
    let mut penalty = 0i64;
    let mut run = 0usize;
    for &b in raw {
        if b >= 0x80 {
            run += 1;
            if run >= 2 {
                penalty -= 6;
            }
        } else {
            run = 0;
        }
    }
    penalty
}
