//! RFC 2617 / RFC 7616 HTTP Digest Authentication (`MD5`, `SHA-256`, `SHA-512-256`,
//! `-sess`, `qop=auth` / `qop=auth-int`, `charset=UTF-8`, `userhash`, and `stale`).

use std::collections::HashMap;
use std::fmt::Write as _;

use sha2::{Digest as _, Sha256, Sha512_256};
use uuid::Uuid;

/// Error produced when parsing or answering a `WWW-Authenticate: Digest` challenge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DigestError {
    Malformed,
    Unsupported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DigestAlgo {
    Md5,
    Sha256,
    Sha512_256,
}

impl DigestAlgo {
    fn strength(self) -> u8 {
        match self {
            Self::Md5 => 1,
            Self::Sha256 => 2,
            Self::Sha512_256 => 3,
        }
    }

    fn token(self, sess: bool) -> &'static str {
        match (self, sess) {
            (Self::Md5, false) => "MD5",
            (Self::Md5, true) => "MD5-sess",
            (Self::Sha256, false) => "SHA-256",
            (Self::Sha256, true) => "SHA-256-sess",
            (Self::Sha512_256, false) => "SHA-512-256",
            (Self::Sha512_256, true) => "SHA-512-256-sess",
        }
    }

    fn hash_hex(self, data: &[u8]) -> String {
        match self {
            Self::Md5 => hex_lower(&md5_digest(data)),
            Self::Sha256 => {
                let out = Sha256::digest(data);
                hex_lower(out.as_slice())
            }
            Self::Sha512_256 => {
                let out = Sha512_256::digest(data);
                hex_lower(out.as_slice())
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DigestQop {
    Auth,
    AuthInt,
}

impl DigestQop {
    fn as_str(self) -> &'static str {
        match self {
            Self::Auth => "auth",
            Self::AuthInt => "auth-int",
        }
    }
}

/// Parsed HTTP Digest challenge capable of generating `Authorization: Digest ...` headers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DigestChallenge {
    pub realm: String,
    pub nonce: String,
    pub opaque: Option<String>,
    pub stale: bool,
    pub userhash: bool,
    pub utf8_charset: bool,
    algo: DigestAlgo,
    sess: bool,
    qop: Option<DigestQop>,
    nc: u32,
}

impl DigestChallenge {
    /// Returns `true` when the server flagged the previous nonce as `stale=true`.
    pub fn is_stale(&self) -> bool {
        self.stale
    }

    /// Returns the server challenge nonce.
    pub fn nonce(&self) -> &str {
        &self.nonce
    }

    /// Computes an `Authorization: Digest ...` header using a freshly generated `cnonce`.
    pub fn authorization(
        &mut self,
        username: &str,
        password: &str,
        method: &str,
        request_target: &str,
        body: &str,
    ) -> Result<String, DigestError> {
        let cnonce = Uuid::new_v4().simple().to_string();
        self.authorization_with_cnonce(username, password, method, request_target, body, &cnonce)
    }

    /// Deterministic variant of [`Self::authorization`] accepting an explicit `cnonce` (for RFC tests).
    pub fn authorization_with_cnonce(
        &mut self,
        username: &str,
        password: &str,
        method: &str,
        request_target: &str,
        body: &str,
        cnonce: &str,
    ) -> Result<String, DigestError> {
        if username.chars().any(char::is_control)
            || request_target.chars().any(char::is_control)
            || cnonce.chars().any(char::is_control)
        {
            return Err(DigestError::Malformed);
        }
        if !username.is_ascii() && !self.utf8_charset && !self.userhash {
            return Err(DigestError::Unsupported);
        }

        self.nc = self.nc.saturating_add(1);
        let nc_hex = format!("{:08x}", self.nc);

        let a1_base = self
            .algo
            .hash_hex(format!("{username}:{}:{password}", self.realm).as_bytes());
        let ha1 = if self.sess {
            self.algo
                .hash_hex(format!("{a1_base}:{}:{cnonce}", self.nonce).as_bytes())
        } else {
            a1_base
        };

        let ha2 = match self.qop {
            Some(DigestQop::AuthInt) => {
                let entity_hash = self.algo.hash_hex(body.as_bytes());
                self.algo
                    .hash_hex(format!("{method}:{request_target}:{entity_hash}").as_bytes())
            }
            _ => self
                .algo
                .hash_hex(format!("{method}:{request_target}").as_bytes()),
        };

        let response = match self.qop {
            Some(qop) => self.algo.hash_hex(
                format!("{ha1}:{}:{nc_hex}:{cnonce}:{}:{ha2}", self.nonce, qop.as_str()).as_bytes(),
            ),
            None => self
                .algo
                .hash_hex(format!("{ha1}:{}:{ha2}", self.nonce).as_bytes()),
        };

        let mut header = String::from("Digest ");
        if self.userhash {
            let hashed_user = self
                .algo
                .hash_hex(format!("{username}:{}", self.realm).as_bytes());
            let _ = write!(header, "username=\"{hashed_user}\"");
        } else if self.utf8_charset && !username.is_ascii() {
            header.push_str("username*=UTF-8''");
            for byte in username.bytes() {
                if byte.is_ascii_alphanumeric() {
                    header.push(char::from(byte));
                } else {
                    let _ = write!(header, "%{byte:02X}");
                }
            }
        } else {
            let _ = write!(header, "username=\"{}\"", escape_quoted(username));
        }

        let _ = write!(
            header,
            ", realm=\"{}\", nonce=\"{}\", uri=\"{}\", response=\"{response}\", algorithm={}",
            escape_quoted(&self.realm),
            escape_quoted(&self.nonce),
            escape_quoted(request_target),
            self.algo.token(self.sess),
        );
        if let Some(qop) = self.qop {
            let _ = write!(
                header,
                ", qop={}, nc={nc_hex}, cnonce=\"{}\"",
                qop.as_str(),
                escape_quoted(cnonce),
            );
        }
        if let Some(opaque) = &self.opaque {
            let _ = write!(header, ", opaque=\"{}\"", escape_quoted(opaque));
        }
        if self.userhash {
            header.push_str(", userhash=true");
        }

        if !header.is_ascii() {
            return Err(DigestError::Unsupported);
        }
        if !header.bytes().all(|b| matches!(b, b'\t' | b' '..=b'~')) {
            return Err(DigestError::Malformed);
        }
        Ok(header)
    }
}

/// Parses one or more `WWW-Authenticate` header values and selects the strongest supported Digest challenge.
pub fn parse_digest_challenge(headers: &[&str]) -> Result<Option<DigestChallenge>, DigestError> {
    let mut chosen: Option<(u8, DigestChallenge)> = None;
    let mut first_error: Option<DigestError> = None;

    for (scheme, fields) in headers.iter().flat_map(|h| split_challenges(h)) {
        if !scheme.eq_ignore_ascii_case("Digest") {
            continue;
        }
        match parse_single_digest(fields) {
            Ok(challenge) => {
                let strength = challenge.algo.strength();
                if chosen.as_ref().is_none_or(|(prev, _)| strength > *prev) {
                    chosen = Some((strength, challenge));
                }
            }
            Err(err) => {
                first_error.get_or_insert(err);
            }
        }
    }

    match chosen {
        Some((_, challenge)) => Ok(Some(challenge)),
        None => first_error.map_or(Ok(None), Err),
    }
}

/// Returns `true` when any `WWW-Authenticate` header advertises HTTP `Basic` authentication.
pub fn offers_basic(headers: &[&str]) -> bool {
    headers
        .iter()
        .flat_map(|h| split_challenges(h))
        .any(|(scheme, _)| scheme.eq_ignore_ascii_case("Basic"))
}

fn split_challenges(header: &str) -> Vec<(&str, Vec<&str>)> {
    let mut in_quotes = false;
    let mut escaped = false;
    let mut start = 0usize;
    let mut challenges: Vec<(&str, Vec<&str>)> = Vec::new();

    let commas = header.char_indices().filter_map(|(idx, ch)| {
        match ch {
            _ if escaped => escaped = false,
            '\\' if in_quotes => escaped = true,
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => return Some(idx),
            _ => {}
        }
        None
    });

    for end in commas.chain(std::iter::once(header.len())) {
        let part = header[start..end].trim();
        start = end.saturating_add(1);
        if part.is_empty() {
            continue;
        }
        let name_end = part
            .find(|ch: char| ch == '=' || ch.is_ascii_whitespace())
            .unwrap_or(part.len());
        let (name, tail) = part.split_at(name_end);
        let tail = tail.trim_start();
        if tail.starts_with('=') {
            if let Some((_, fields)) = challenges.last_mut() {
                fields.push(part);
            }
        } else {
            let fields = if tail.is_empty() {
                Vec::new()
            } else {
                vec![tail]
            };
            challenges.push((name, fields));
        }
    }
    challenges
}

fn parse_single_digest(fields: Vec<&str>) -> Result<DigestChallenge, DigestError> {
    use DigestError::{Malformed, Unsupported};

    let mut values = HashMap::new();
    for field in fields {
        let (key, val) = field.split_once('=').ok_or(Malformed)?;
        let key = key.trim();
        if !is_token(key)
            || values
                .insert(key.to_ascii_lowercase(), decode_value(val.trim())?)
                .is_some()
        {
            return Err(Malformed);
        }
    }

    let realm = values.remove("realm").ok_or(Malformed)?;
    let nonce = values
        .remove("nonce")
        .filter(|n| !n.is_empty())
        .ok_or(Malformed)?;

    let (algo, sess) = match values.get("algorithm") {
        Some(raw) => {
            let upper = raw.to_ascii_uppercase();
            let base = upper.strip_suffix("-SESS");
            let algo = match base.unwrap_or(&upper) {
                "MD5" => DigestAlgo::Md5,
                "SHA-256" => DigestAlgo::Sha256,
                "SHA-512-256" => DigestAlgo::Sha512_256,
                _ => return Err(Unsupported),
            };
            (algo, base.is_some())
        }
        None => (DigestAlgo::Md5, false),
    };

    let qop = match values.get("qop") {
        Some(raw) => {
            let mut has_auth = false;
            let mut has_auth_int = false;
            for entry in raw.split(',') {
                let token = entry.trim();
                if token.eq_ignore_ascii_case("auth") {
                    has_auth = true;
                } else if token.eq_ignore_ascii_case("auth-int") {
                    has_auth_int = true;
                }
            }
            if has_auth {
                Some(DigestQop::Auth)
            } else if has_auth_int {
                Some(DigestQop::AuthInt)
            } else {
                return Err(Unsupported);
            }
        }
        None => None,
    };

    if sess && qop.is_none() {
        return Err(Unsupported);
    }

    let utf8_charset = match values.get("charset") {
        Some(v) if v.eq_ignore_ascii_case("UTF-8") => true,
        Some(_) => return Err(Unsupported),
        None => false,
    };

    Ok(DigestChallenge {
        realm,
        nonce,
        opaque: values.remove("opaque"),
        stale: values
            .get("stale")
            .is_some_and(|v| v.eq_ignore_ascii_case("true")),
        userhash: values
            .get("userhash")
            .is_some_and(|v| v.eq_ignore_ascii_case("true")),
        utf8_charset,
        algo,
        sess,
        qop,
        nc: 0,
    })
}

fn is_token(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

fn decode_value(value: &str) -> Result<String, DigestError> {
    let Some(quoted) = value.strip_prefix('"') else {
        return is_token(value)
            .then(|| value.to_owned())
            .ok_or(DigestError::Malformed);
    };
    let mut decoded = String::new();
    let mut chars = quoted.chars();
    while let Some(ch) = chars.next() {
        let ch = match ch {
            '"' if chars.as_str().is_empty() => return Ok(decoded),
            '"' => break,
            '\\' => chars.next().ok_or(DigestError::Malformed)?,
            other => other,
        };
        if ch.is_control() && ch != '\t' {
            break;
        }
        decoded.push(ch);
    }
    Err(DigestError::Malformed)
}

fn escape_quoted(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        if matches!(ch, '"' | '\\') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Pure-Rust RFC 1321 MD5 message digest (used exclusively for HTTP Digest RFC 2617/7616).
pub(crate) fn md5_digest(input: &[u8]) -> [u8; 16] {
    const SHIFTS: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22,
        5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20,
        4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23,
        6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613,
        0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193,
        0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d,
        0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
        0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122,
        0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa,
        0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244,
        0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb,
        0xeb86d391,
    ];

    let bit_len = (input.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(input.len() + 72);
    padded.extend_from_slice(input);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_le_bytes());

    let mut a0: u32 = 0x6745_2301;
    let mut b0: u32 = 0xefcd_ab89;
    let mut c0: u32 = 0x98ba_dcfe;
    let mut d0: u32 = 0x1032_5476;

    for chunk in padded.as_chunks::<64>().0 {
        let mut m = [0u32; 16];
        for (i, word) in m.iter_mut().enumerate() {
            let off = i * 4;
            *word = u32::from_le_bytes([
                chunk[off],
                chunk[off + 1],
                chunk[off + 2],
                chunk[off + 3],
            ]);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | ((!b) & d), i),
                16..=31 => ((d & b) | ((!d) & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | (!d)), (7 * i) % 16),
            };
            let temp = d;
            d = c;
            c = b;
            let sum = a.wrapping_add(f).wrapping_add(K[i]).wrapping_add(m[g]);
            b = b.wrapping_add(sum.rotate_left(SHIFTS[i]));
            a = temp;
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }

    let mut out = [0u8; 16];
    out[0..4].copy_from_slice(&a0.to_le_bytes());
    out[4..8].copy_from_slice(&b0.to_le_bytes());
    out[8..12].copy_from_slice(&c0.to_le_bytes());
    out[12..16].copy_from_slice(&d0.to_le_bytes());
    out
}
