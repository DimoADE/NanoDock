//! Zero-dependency secret / credential detector & masker for Coding Agent commands, diffs,
//! and terminal command notices.
//!
//! Adapted from ReUI (`MIT OR Apache-2.0`).

/// Visual placeholder replacing detected credentials.
pub const SECRET_MASK: &str = "\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}";

/// Returns `true` when `text` contains a well-known credential shape or is a high-entropy token.
pub fn looks_secret(text: &str) -> bool {
    let text = text.trim();
    private_key(text) || tokens(text).any(known_token) || random_token(text)
}

/// Replaces PEM/OpenSSH/PGP private key bodies, known API tokens (AWS, GitHub, Slack, Stripe,
/// Google, JWT), and high-entropy random tokens in `text` with [`SECRET_MASK`].
pub fn mask_secrets(text: &str) -> String {
    let mut lines = Vec::new();
    let mut in_key = false;
    for line in text.split('\n') {
        let marker = line.trim().trim_matches(['\'', '"']);
        if in_key {
            if marker.starts_with("-----END ") {
                in_key = false;
                lines.push(line.to_owned());
            } else if marker.is_empty() {
                lines.push(line.to_owned());
            } else {
                lines.push(SECRET_MASK.to_owned());
            }
        } else if marker.starts_with("-----BEGIN ")
            && (marker.ends_with("PRIVATE KEY-----") || marker.ends_with("PRIVATE KEY BLOCK-----"))
        {
            in_key = true;
            lines.push(line.to_owned());
        } else {
            lines.push(mask_words(line));
        }
    }
    lines.join("\n")
}

fn mask_words(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    for (idx, word) in line.split(' ').enumerate() {
        if idx > 0 {
            out.push(' ');
        }
        let core = word.trim_matches(['\'', '"', ',', ';', ')', '(']);
        let value = core
            .split_once('=')
            .map_or(core, |(_, v)| v.trim_matches(['\'', '"']));
        if random_token(value) {
            out.push_str(&word.replacen(value, SECRET_MASK, 1));
        } else {
            out.push_str(&mask_tokens(word));
        }
    }
    out
}

fn mask_tokens(word: &str) -> String {
    let is_token = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.');
    let mut out = String::with_capacity(word.len());
    let mut rest = word;
    while let Some(start) = rest.find(is_token) {
        out.push_str(&rest[..start]);
        let run = &rest[start..];
        let end = run.find(|c: char| !is_token(c)).unwrap_or(run.len());
        let token = &run[..end];
        let core = token.trim_matches(['.', '-']);
        if core.len() >= 20 && (known_token(core) || random_token(core)) {
            out.push_str(&token.replacen(core, SECRET_MASK, 1));
        } else {
            out.push_str(token);
        }
        rest = &run[end..];
    }
    out.push_str(rest);
    out
}

fn private_key(text: &str) -> bool {
    let Some(start) = text.find("-----BEGIN ") else {
        return false;
    };
    let rest = &text[start..];
    let Some((header, body)) = rest.split_once('\n') else {
        return false;
    };
    let header = header.trim();
    let is_key = header.ends_with("PRIVATE KEY-----")
        || header == "-----BEGIN PGP PRIVATE KEY BLOCK-----";
    (is_key
        && body
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '='))
            .count()
            >= 64)
        || (rest.len() > header.len() && private_key(&rest[header.len()..]))
}

fn tokens(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')))
        .map(|t| t.trim_matches(['.', '-']))
        .filter(|t| t.len() >= 20)
}

fn known_token(t: &str) -> bool {
    let all = |s: &str, f: fn(u8) -> bool| s.bytes().all(f);
    let alnum = |b: u8| b.is_ascii_alphanumeric();
    if t.len() == 20 && (t.starts_with("AKIA") || t.starts_with("ASIA")) {
        let id = &t[4..];
        return all(id, |b| b.is_ascii_uppercase() || (b'2'..=b'7').contains(&b))
            && id.bytes().any(|b| b.is_ascii_digit());
    }
    for prefix in ["ghp_", "gho_", "ghu_", "ghs_", "ghr_"] {
        if let Some(rest) = t.strip_prefix(prefix) {
            return (30..=255).contains(&rest.len()) && all(rest, alnum);
        }
    }
    if let Some(rest) = t.strip_prefix("github_pat_") {
        return rest.len() >= 40 && all(rest, |b| b.is_ascii_alphanumeric() || b == b'_');
    }
    if t.len() > 5
        && t.starts_with("xox")
        && b"abprs".contains(&t.as_bytes()[3])
        && t.as_bytes()[4] == b'-'
    {
        let rest = &t[5..];
        return rest.len() >= 10
            && all(rest, |b| b.is_ascii_alphanumeric() || b == b'-')
            && rest.bytes().any(|b| b.is_ascii_digit());
    }
    for prefix in ["sk_live_", "rk_live_"] {
        if let Some(rest) = t.strip_prefix(prefix) {
            return rest.len() >= 16 && all(rest, alnum);
        }
    }
    if let Some(rest) = t.strip_prefix("AIza") {
        return rest.len() == 35
            && all(rest, |b| {
                b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
            });
    }
    is_jwt(t)
}

fn is_jwt(t: &str) -> bool {
    let parts: Vec<&str> = t.split('.').collect();
    if parts.len() != 3 || !parts[0].starts_with("eyJ") || parts[1].len() < 4 {
        return false;
    }
    if !parts.iter().all(|p| {
        p.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    }) {
        return false;
    }
    base64url(parts[0])
        .and_then(|h| String::from_utf8(h).ok())
        .is_some_and(|h| h.trim_start().starts_with('{') && h.contains("\"alg\""))
}

fn base64url(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for b in s.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

fn random_token(t: &str) -> bool {
    let n = t.len();
    if !(32..=512).contains(&n) || !t.is_ascii() || t.contains(char::is_whitespace) {
        return false;
    }
    let path = t.contains('\\')
        || t.starts_with(['/', '~', '.'])
        || t.as_bytes().get(1) == Some(&b':');
    if path || t.contains(['.', '@']) || t.contains("://") || t.starts_with('#') || is_uuid(t) {
        return false;
    }
    let hex = t.strip_prefix("0x").unwrap_or(t);
    if hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return false;
    }
    let has = |f: fn(&u8) -> bool| t.as_bytes().iter().any(f);
    if !(has(u8::is_ascii_lowercase) && has(u8::is_ascii_uppercase) && has(u8::is_ascii_digit)) {
        return false;
    }
    let bytes = t.as_bytes();
    let (mut wordy, mut i) = (0usize, 0usize);
    while i < n {
        let start = i;
        while i < n && bytes[i].is_ascii_lowercase() {
            i += 1;
        }
        let run = i - start;
        if run >= 3 {
            wordy += run + usize::from(start > 0 && bytes[start - 1].is_ascii_uppercase());
        }
        i += usize::from(run == 0);
    }
    if wordy * 2 >= n {
        return false;
    }
    shannon_entropy(t) >= 4.0
}

fn is_uuid(t: &str) -> bool {
    let t = t.trim_matches(['{', '}']);
    let groups: Vec<&str> = t.split('-').collect();
    groups.iter().map(|g| g.len()).eq([8, 4, 4, 4, 12])
        && groups
            .iter()
            .all(|g| g.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn shannon_entropy(t: &str) -> f64 {
    let mut counts = [0u32; 256];
    for b in t.bytes() {
        counts[usize::from(b)] += 1;
    }
    let n = t.len() as f64;
    counts
        .iter()
        .filter(|&&c| c > 0)
        .map(|&c| f64::from(c) / n)
        .map(|p| -p * p.log2())
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_github_token_without_touching_normal_commands() {
        let tok = ["gh", "p_wWPw5k4aXcaT4fNP0UcnZwJUVFk6LO0pINUx"].concat();
        let cmd = format!("gh auth login --with-token {tok}");
        let masked = mask_secrets(&cmd);
        assert!(looks_secret(&tok));
        assert!(!masked.contains(&tok[..8]));
        assert!(masked.contains(SECRET_MASK));

        let safe = "cargo test -p shell-island-ai -- --nocapture";
        assert!(!looks_secret(safe));
        assert_eq!(mask_secrets(safe), safe);
    }
}
