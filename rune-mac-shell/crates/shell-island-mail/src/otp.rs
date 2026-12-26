//! Chinese & English OTP verification code extractor and privacy auto-hide manager.

use shell_island_core::OtpCard;

/// Supported auto-hide countdown policies for displayed verification codes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum OtpAutoHidePolicy {
    Secs30,
    #[default]
    Secs60,
    Secs300,
}

impl OtpAutoHidePolicy {
    pub const fn as_secs(self) -> u32 {
        match self {
            Self::Secs30 => 30,
            Self::Secs60 => 60,
            Self::Secs300 => 300,
        }
    }

    pub const fn from_secs(secs: u32) -> Self {
        match secs {
            0..=45 => Self::Secs30,
            46..=180 => Self::Secs60,
            _ => Self::Secs300,
        }
    }
}

/// Manages active OTP auto-masking countdown and explicit reveal resets.
#[derive(Debug, Clone, Default)]
pub struct OtpPrivacyManager {
    policy: OtpAutoHidePolicy,
    active: Option<OtpCard>,
}

impl OtpPrivacyManager {
    pub const fn new(policy: OtpAutoHidePolicy) -> Self {
        Self {
            policy,
            active: None,
        }
    }

    pub const fn policy(&self) -> OtpAutoHidePolicy {
        self.policy
    }

    pub fn set_policy(&mut self, policy: OtpAutoHidePolicy) {
        self.policy = policy;
        if let Some(card) = &mut self.active
            && !card.masked
            && card.auto_hide_remaining_secs > policy.as_secs()
        {
            card.auto_hide_remaining_secs = policy.as_secs();
        }
    }

    /// Sets a newly received OTP card and arms the auto-hide countdown.
    pub fn activate(&mut self, mut card: OtpCard) {
        card.auto_hide_remaining_secs = self.policy.as_secs();
        card.masked = false;
        self.active = Some(card);
    }

    /// Sets a newly received OTP card with a caller-clamped remaining lifetime (honoring explicit
    /// code expiration and message age). Ignores already-expired (`remaining_secs == 0`) codes.
    pub fn activate_with_limit(&mut self, mut card: OtpCard, remaining_secs: u32) {
        let clamped = remaining_secs.min(self.policy.as_secs());
        if clamped == 0 {
            return;
        }
        card.auto_hide_remaining_secs = clamped;
        card.masked = false;
        self.active = Some(card);
    }

    /// Temporarily reveals a previously hidden or historical OTP card for `duration_secs`
    /// (aligned with Daozai's 15-second explicit reveal window).
    pub fn reveal_temporary(&mut self, mut card: OtpCard, duration_secs: u32) {
        card.auto_hide_remaining_secs = duration_secs.clamp(5, self.policy.as_secs());
        card.masked = false;
        self.active = Some(card);
    }

    /// Advances the countdown by `elapsed_secs`. Masks the code when the timer reaches 0.
    /// Returns `true` if the active OTP state changed.
    pub fn tick(&mut self, elapsed_secs: u32) -> bool {
        if elapsed_secs == 0 {
            return false;
        }
        let Some(card) = &mut self.active else {
            return false;
        };
        if card.masked {
            return false;
        }
        let next = card.auto_hide_remaining_secs.saturating_sub(elapsed_secs);
        let changed = next != card.auto_hide_remaining_secs || next == 0;
        card.auto_hide_remaining_secs = next;
        if next == 0 {
            card.masked = true;
        }
        changed
    }

    /// Explicitly reveals the active OTP card (when `mail_id` matches or is empty) and resets the
    /// countdown back to the configured policy duration.
    pub fn reveal(&mut self, mail_id: &str) -> bool {
        let Some(card) = &mut self.active else {
            return false;
        };
        if !mail_id.is_empty() && card.mail_id != mail_id {
            return false;
        }
        card.masked = false;
        card.auto_hide_remaining_secs = self.policy.as_secs();
        true
    }

    /// Immediately masks the active OTP card.
    pub fn mask_now(&mut self) {
        if let Some(card) = &mut self.active {
            card.masked = true;
            card.auto_hide_remaining_secs = 0;
        }
    }

    pub fn clear(&mut self) {
        self.active = None;
    }

    pub fn clear_if_mail(&mut self, mail_id: &str) {
        if self
            .active
            .as_ref()
            .is_some_and(|card| card.mail_id == mail_id)
        {
            self.active = None;
        }
    }

    pub fn clear_if_account(&mut self, account_id: &str) {
        if self
            .active
            .as_ref()
            .is_some_and(|card| card.account_id == account_id)
        {
            self.active = None;
        }
    }

    pub fn active_card(&self) -> Option<OtpCard> {
        self.active.clone()
    }
}

/// Returns the UI display string for an OTP card, masking characters once auto-hide has elapsed.
pub fn display_otp_code(card: &OtpCard) -> String {
    if card.masked {
        let width = card.code.chars().count().clamp(4, 8);
        "•".repeat(width)
    } else {
        card.code.clone()
    }
}

/// Applies Daozai-aligned OTP display privacy to a cloned [`shell_island_core::MailDetail`]:
/// when `otp_enabled` is true and the message's OTP is not currently active & unmasked, masks
/// the code digits in subject/paragraphs and replaces `otp_code` with `"••••••"`.
pub(crate) fn apply_detail_otp_privacy(
    mut detail: shell_island_core::MailDetail,
    otp_enabled: bool,
    active_otp: Option<&OtpCard>,
) -> shell_island_core::MailDetail {
    if otp_enabled && let Some(code) = detail.otp_code.clone() {
        let currently_visible = active_otp.is_some_and(|card| {
            card.mail_id == detail.mail_id && !card.masked && card.auto_hide_remaining_secs > 0
        });
        if !currently_visible {
            detail.subject = mask_otp_in_text(&detail.subject, &code);
            for p in &mut detail.paragraphs {
                *p = mask_otp_in_text(p, &code);
            }
            detail.otp_code = Some("••••••".to_owned());
        }
    }
    detail
}

/// Masks occurrences of `code` (including full-width / hyphen / space / zero-width variants)
/// inside `text` as `"••••••"` (aligned with Daozai's `mail_privacy::mask`).
pub fn mask_otp_in_text(text: &str, code: &str) -> String {
    let target: Vec<char> = code
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if target.is_empty() {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        let mut j = i;
        let mut matched = 0;
        while j < chars.len() && matched < target.len() {
            let ch = normalize_otp_char(chars[j]);
            if ch == Some(target[matched]) {
                matched += 1;
                j += 1;
            } else if matched > 0 && is_otp_separator(chars[j]) {
                j += 1;
            } else {
                break;
            }
        }
        if matched == target.len() {
            out.push_str("••••••");
            i = j;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn normalize_otp_char(c: char) -> Option<char> {
    let norm = match c {
        '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
        _ => c,
    };
    norm.is_ascii_alphanumeric()
        .then(|| norm.to_ascii_lowercase())
}

fn is_otp_separator(c: char) -> bool {
    matches!(
        c,
        ' ' | '-'
            | '\u{ff0d}'
            | '\u{3000}'
            | '\u{200b}'
            | '\u{200c}'
            | '\u{200d}'
            | '\u{feff}'
            | '\u{2060}'
    )
}

/// Extracts an explicit relative OTP lifetime (in seconds, `1..=3600`) stated in the same short
/// sentence as `code` (e.g. `"有效期30秒"`, `"5分钟内有效"`, `"valid for 5 minutes"`).
/// Unrelated session/membership durations or conflicting values return `None`.
pub fn extract_explicit_otp_lifetime_secs(subject: &str, body: &str, code: &str) -> Option<u32> {
    let code_trim = code.trim();
    if code_trim.is_empty() {
        return None;
    }
    let mut values = Vec::new();
    for sentence in subject
        .split(['。', '!', '！', '\n', ';', '；'])
        .chain(body.split(['。', '!', '！', '\n', ';', '；']))
    {
        if sentence.chars().count() > 240 || !sentence.contains(code_trim) {
            continue;
        }
        let lower = sentence.to_ascii_lowercase();
        let has_otp_ctx = sentence.contains("验证码")
            || sentence.contains("驗證碼")
            || lower.contains("verification code")
            || lower.contains("one-time")
            || lower.contains("otp")
            || lower.contains("passcode");
        if !has_otp_ctx {
            continue;
        }
        if let Some(secs) = parse_sentence_lifetime_after_code(sentence, code_trim) {
            values.push(secs);
        }
    }
    let first = *values.first()?;
    values.iter().all(|v| *v == first).then_some(first)
}

fn parse_sentence_lifetime_after_code(sentence: &str, code: &str) -> Option<u32> {
    let idx = sentence.find(code)?;
    let tail = &sentence[idx + code.len()..];
    let tail_low = tail.to_ascii_lowercase();
    if tail.contains("会员") || tail.contains("會員") || tail_low.contains("membership") {
        return None;
    }
    let bytes = tail_low.as_bytes();
    let mut found = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if !bytes[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i - start > 3 {
            continue;
        }
        let Ok(n) = tail_low[start..i].parse::<u32>() else {
            continue;
        };
        let rest = tail_low[i..].trim_start();
        let before = tail_low[..start].trim_end();
        let (unit_mult, after_unit) = if let Some(r) = rest.strip_prefix("秒钟") {
            (1u32, r)
        } else if let Some(r) = rest.strip_prefix('秒') {
            (1u32, r)
        } else if let Some(r) = rest.strip_prefix("seconds") {
            (1u32, r)
        } else if let Some(r) = rest.strip_prefix("second") {
            (1u32, r)
        } else if let Some(r) = rest.strip_prefix("分钟") {
            (60u32, r)
        } else if let Some(r) = rest.strip_prefix("分鐘") {
            (60u32, r)
        } else if let Some(r) = rest.strip_prefix("minutes") {
            (60u32, r)
        } else if let Some(r) = rest.strip_prefix("minute") {
            (60u32, r)
        } else if let Some(r) = rest.strip_prefix("mins") {
            (60u32, r)
        } else if let Some(r) = rest.strip_prefix("min") {
            (60u32, r)
        } else if let Some(r) = rest.strip_prefix("小时") {
            (3600u32, r)
        } else if let Some(r) = rest.strip_prefix("小時") {
            (3600u32, r)
        } else if let Some(r) = rest.strip_prefix("hours") {
            (3600u32, r)
        } else if let Some(r) = rest.strip_prefix("hour") {
            (3600u32, r)
        } else {
            continue;
        };
        let valid_cue = before.contains("有效")
            || before.contains("valid for")
            || before.contains("expires in")
            || before.contains("expire in")
            || after_unit.starts_with("内有效")
            || after_unit.starts_with("內有效")
            || after_unit.starts_with("后失效")
            || after_unit.starts_with("後失效")
            || after_unit.starts_with("内使用");
        if !valid_cue {
            continue;
        }
        let secs = n.checked_mul(unit_mult)?;
        if secs == 0 || secs > 3600 {
            return None;
        }
        found.push(secs);
    }
    let first = *found.first()?;
    found.iter().all(|v| *v == first).then_some(first)
}

const ZH_OTP_KEYWORDS: &[&str] = &[
    "验证码",
    "校验码",
    "动态码",
    "安全码",
    "认证码",
    "登录码",
    "确认码",
    "动态口令",
    "一次性密码",
    "短信码",
    "口令",
];

const EN_OTP_KEYWORDS: &[&str] = &[
    "verification code",
    "verify code",
    "security code",
    "login code",
    "sign-in code",
    "signin code",
    "confirmation code",
    "authentication code",
    "auth code",
    "one-time password",
    "one time password",
    "one-time passcode",
    "one-time code",
    "passcode",
    "pin code",
    "otp",
    "2fa",
    "mfa",
];

const MONEY_PREFIXES: &[&str] = &[
    "¥", "￥", "$", "€", "£", "usd", "cny", "rmb", "hkd", "eur", "gbp", "金额", "支付", "消费",
    "扣除", "实付", "应付", "合计", "总计", "price", "total", "amount", "paid", "charge",
];

const MONEY_SUFFIXES: &[&str] = &[
    "元", "块", "美元", "人民币", "港币", "usd", "cny", "rmb", "eur", "gbp", "%", "折",
];

const ORDER_OR_ID_PREFIXES: &[&str] = &[
    "订单号",
    "订单编号",
    "订单",
    "运单号",
    "快递单号",
    "发票号",
    "流水号",
    "交易号",
    "工单号",
    "单号",
    "编号",
    "账号",
    "卡号",
    "尾号",
    "电话",
    "热线",
    "客服",
    "传真",
    "邮编",
    "order no",
    "order id",
    "order #",
    "order",
    "invoice",
    "tracking",
    "ticket",
    "reference",
    "ref",
    "account",
    "card",
    "phone",
    "tel",
    "fax",
    "zip",
    "postal",
];

const TECHNICAL_FALSE_TOKENS: &[&str] = &[
    "utf8", "base64", "sha256", "sha512", "html5", "oauth2", "imap4", "tls12", "tls13", "rfc2047",
    "iso8601", "http2", "http3", "ipv4", "ipv6",
];

const UNIT_SUFFIXES: &[&str] = &[
    "mins", "min", "secs", "sec", "hrs", "hr", "ms", "px", "em", "rem", "kb", "mb", "gb", "tb",
    "days", "day",
];

#[derive(Debug, Clone)]
struct Candidate {
    code: String,
    score: i32,
}

/// Extracts a 4–8 character numeric or alphanumeric verification code from an email's subject and
/// body, filtering out years, dates, monetary amounts, order/invoice numbers, and URLs.
pub fn extract_otp(subject: &str, body: &str) -> Option<String> {
    let mut best: Option<Candidate> = None;
    scan_text_for_otp(subject, 40, &mut best);
    scan_text_for_otp(body, 0, &mut best);
    best.map(|c| c.code)
}

fn scan_text_for_otp(text: &str, source_bonus: i32, best: &mut Option<Candidate>) {
    if text.trim().is_empty() {
        return;
    }
    let spans = find_keyword_spans(text);
    for (kw_start, kw_end) in spans {
        collect_window_candidates(text, kw_start, kw_end, source_bonus, best);
    }
}

fn find_keyword_spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    for kw in ZH_OTP_KEYWORDS {
        for (idx, _) in text.match_indices(kw) {
            spans.push((idx, idx + kw.len()));
        }
    }

    let bytes = text.as_bytes();
    for kw in EN_OTP_KEYWORDS {
        let kw_len = kw.len();
        if bytes.len() < kw_len {
            continue;
        }
        let mut i = 0;
        while i + kw_len <= bytes.len() {
            if !text.is_char_boundary(i) || !text.is_char_boundary(i + kw_len) {
                i += 1;
                continue;
            }
            let slice = &text[i..i + kw_len];
            if slice.eq_ignore_ascii_case(kw) && has_ascii_word_boundaries(bytes, i, i + kw_len) {
                spans.push((i, i + kw_len));
                i += kw_len;
            } else {
                i += 1;
            }
        }
    }

    spans.sort_unstable();
    spans.dedup();
    spans
}

fn has_ascii_word_boundaries(bytes: &[u8], start: usize, end: usize) -> bool {
    let left_ok = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
    let right_ok = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
    left_ok && right_ok
}

fn collect_window_candidates(
    text: &str,
    kw_start: usize,
    kw_end: usize,
    source_bonus: i32,
    best: &mut Option<Candidate>,
) {
    let fwd_end = clamp_char_boundary_forward(text, (kw_end + 112).min(text.len()));
    let fwd_tokens = tokenize_candidates(text, kw_end, fwd_end);
    for (tok_start, tok_end, normalized) in fwd_tokens {
        if is_rejected_context(text, tok_start, tok_end, Some(kw_end), &normalized) {
            continue;
        }
        let dist = text[kw_end..tok_start].chars().count();
        let score = score_candidate(&normalized, dist, true, source_bonus);
        update_best(best, normalized, score);
    }

    let bwd_start = clamp_char_boundary_backward(text, kw_start.saturating_sub(48));
    let bwd_tokens = tokenize_candidates(text, bwd_start, kw_start);
    for (tok_start, tok_end, normalized) in bwd_tokens {
        if text[tok_end..kw_start].contains('\n') {
            continue;
        }
        if is_rejected_context(text, tok_start, tok_end, None, &normalized) {
            continue;
        }
        let dist = text[tok_end..kw_start].chars().count();
        let score = score_candidate(&normalized, dist, false, source_bonus);
        update_best(best, normalized, score);
    }
}

fn update_best(best: &mut Option<Candidate>, code: String, score: i32) {
    if best.as_ref().is_none_or(|cur| score > cur.score) {
        *best = Some(Candidate { code, score });
    }
}

fn score_candidate(code: &str, char_dist: usize, forward: bool, source_bonus: i32) -> i32 {
    let len = code.len();
    let all_digits = code.bytes().all(|b| b.is_ascii_digit());
    let mut score = source_bonus;
    score += if forward { 25 } else { 10 };
    score += match (all_digits, len) {
        (true, 6) => 60,
        (true, 4 | 5 | 7 | 8) => 48,
        (false, 6) => 36,
        (false, _) => 28,
        _ => 0,
    };
    score -= (char_dist.min(80) as i32) * 2;
    score
}

/// Scans ASCII alphanumeric tokens (plus `NNN-NNN` hyphenated 6-digit codes) inside `text[start..end]`.
fn tokenize_candidates(text: &str, start: usize, end: usize) -> Vec<(usize, usize, String)> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = start;
    while i < end {
        if !bytes[i].is_ascii_alphanumeric() {
            i += 1;
            continue;
        }
        // Skip tokens that begin mid-word before the window start.
        if i == start && start > 0 && bytes[start - 1].is_ascii_alphanumeric() {
            while i < end && bytes[i].is_ascii_alphanumeric() {
                i += 1;
            }
            continue;
        }
        let tok_start = i;
        while i < bytes.len() && bytes[i].is_ascii_alphanumeric() {
            i += 1;
        }
        let tok_end = i;

        // Check `NNN-NNN` grouped 6-digit code (e.g. `482-910`), ensuring not a date (`2026-04-18`).
        if tok_end - tok_start == 3
            && bytes[tok_start..tok_end].iter().all(u8::is_ascii_digit)
            && tok_end + 4 <= bytes.len()
            && bytes[tok_end] == b'-'
            && bytes[tok_end + 1..tok_end + 4]
                .iter()
                .all(u8::is_ascii_digit)
            && (tok_end + 4 == bytes.len()
                || (!bytes[tok_end + 4].is_ascii_alphanumeric() && bytes[tok_end + 4] != b'-'))
        {
            let combined = format!(
                "{}{}",
                &text[tok_start..tok_end],
                &text[tok_end + 1..tok_end + 4]
            );
            out.push((tok_start, tok_end + 4, combined));
            i = tok_end + 4;
            continue;
        }

        let raw = &text[tok_start..tok_end];
        if is_valid_otp_shape(raw) {
            out.push((tok_start, tok_end, raw.to_owned()));
        }
    }
    out
}

fn is_valid_otp_shape(token: &str) -> bool {
    let len = token.len();
    if !(4..=8).contains(&len) {
        return false;
    }
    let digit_count = token.bytes().filter(u8::is_ascii_digit).count();
    if digit_count == 0 {
        return false;
    }
    if digit_count == len {
        return true;
    }
    let lower = token.to_ascii_lowercase();
    if TECHNICAL_FALSE_TOKENS.contains(&lower.as_str()) {
        return false;
    }
    if UNIT_SUFFIXES.iter().any(|u| {
        lower
            .strip_suffix(u)
            .is_some_and(|prefix| !prefix.is_empty() && prefix.bytes().all(|b| b.is_ascii_digit()))
    }) {
        return false;
    }
    let has_upper = token.bytes().any(|b| b.is_ascii_uppercase());
    let has_lower = token.bytes().any(|b| b.is_ascii_lowercase());
    // Reject purely lowercase words with a single trailing digit (e.g. `step1`, `item2`).
    !(has_lower && !has_upper && digit_count < 2)
}

fn is_rejected_context(
    text: &str,
    tok_start: usize,
    tok_end: usize,
    after_keyword_end: Option<usize>,
    code: &str,
) -> bool {
    if is_inside_url_or_email(text, tok_start, tok_end) {
        return true;
    }
    if is_date_time_or_decimal(text, tok_start, tok_end, code) {
        return true;
    }
    let prefix_floor = after_keyword_end.unwrap_or(0);
    let pre_start = clamp_char_boundary_backward(text, tok_start.saturating_sub(24).max(prefix_floor));
    let raw_pre = &text[pre_start..tok_start];
    let clause_offset = raw_pre
        .rfind(['\n', '\r', '，', ',', '。', '；', ';'])
        .map_or(0, |idx| idx + raw_pre[idx..].chars().next().map_or(1, char::len_utf8));
    let pre_slice = &raw_pre[clause_offset..];
    let pre_lower = pre_slice.to_ascii_lowercase();
    let pre_trimmed = pre_lower.trim_end_matches(|c: char| {
        c.is_whitespace() || matches!(c, ':' | '：' | '#' | '-' | '—' | '.' | '=' | '【' | '[' | '(' | '（')
    });

    if is_money_context(pre_slice, pre_trimmed, text, tok_end) {
        return true;
    }
    if is_order_or_id_context(pre_trimmed) {
        return true;
    }
    // Reject CSS hex colors such as `#1a2b3c` when immediately preceded by `#`.
    if pre_slice.ends_with('#') && code.len() == 6 && code.bytes().all(|b| b.is_ascii_hexdigit()) {
        return true;
    }
    false
}

fn is_inside_url_or_email(text: &str, tok_start: usize, tok_end: usize) -> bool {
    let bytes = text.as_bytes();
    let mut left = tok_start;
    while left > 0 && !bytes[left - 1].is_ascii_whitespace() {
        left -= 1;
    }
    let mut right = tok_end;
    while right < bytes.len() && !bytes[right].is_ascii_whitespace() {
        right += 1;
    }
    let left = clamp_char_boundary_backward(text, left);
    let right = clamp_char_boundary_forward(text, right);
    let word = &text[left..right];
    word.contains("://") || word.contains('@') || word.to_ascii_lowercase().contains("www.")
}

fn is_date_time_or_decimal(text: &str, tok_start: usize, tok_end: usize, code: &str) -> bool {
    let bytes = text.as_bytes();
    // Reject timestamps (`14:30`, `14:30:00`), decimal numbers (`1234.56`), and slash/dash dates (`2026-04-18`, `2026/04/18`).
    if tok_start > 0 && bytes[tok_start - 1] == b':' && tok_start >= 2 && bytes[tok_start - 2].is_ascii_digit() {
        return true;
    }
    if tok_end < bytes.len() && bytes[tok_end] == b':' && tok_end + 1 < bytes.len() && bytes[tok_end + 1].is_ascii_digit() {
        return true;
    }
    for sep in *b"-/." {
        let left_digit_sep = tok_start >= 2
            && bytes[tok_start - 1] == sep
            && bytes[tok_start - 2].is_ascii_digit();
        let right_digit_sep = tok_end + 1 < bytes.len()
            && bytes[tok_end] == sep
            && bytes[tok_end + 1].is_ascii_digit();
        if left_digit_sep || right_digit_sep {
            return true;
        }
    }

    let post = text[tok_end..].trim_start();
    if ["年", "月", "日", "时", "分", "秒", "分钟", "小时", "天"]
        .iter()
        .any(|unit| post.starts_with(unit))
    {
        return true;
    }

    // Reject obvious calendar years (`1990..=2099`) accompanied by copyright or year cues.
    if code.len() == 4
        && let Ok(year) = code.parse::<u16>()
        && (1990..=2099).contains(&year)
    {
        let ctx_start = clamp_char_boundary_backward(text, tok_start.saturating_sub(24));
        let ctx_end = clamp_char_boundary_forward(text, (tok_end + 16).min(text.len()));
        let ctx_lower = text[ctx_start..ctx_end].to_ascii_lowercase();
        if ["copyright", "©", "版权", "year", "date", "日期"]
            .iter()
            .any(|cue| ctx_lower.contains(cue))
        {
            return true;
        }
    }
    false
}

fn is_money_context(pre_slice: &str, pre_trimmed: &str, text: &str, tok_end: usize) -> bool {
    let imm_pre = pre_slice.trim_end();
    if imm_pre.ends_with('¥')
        || imm_pre.ends_with('￥')
        || imm_pre.ends_with('$')
        || imm_pre.ends_with('€')
        || imm_pre.ends_with('£')
    {
        return true;
    }
    if MONEY_PREFIXES.iter().any(|p| pre_trimmed.ends_with(p)) {
        return true;
    }
    let post_lower = text[tok_end..].trim_start().to_ascii_lowercase();
    MONEY_SUFFIXES.iter().any(|s| post_lower.starts_with(s))
}

fn is_order_or_id_context(pre_trimmed: &str) -> bool {
    ORDER_OR_ID_PREFIXES
        .iter()
        .any(|prefix| pre_trimmed.ends_with(prefix))
}

fn clamp_char_boundary_backward(s: &str, mut idx: usize) -> usize {
    idx = idx.min(s.len());
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn clamp_char_boundary_forward(s: &str, mut idx: usize) -> usize {
    idx = idx.min(s.len());
    while idx < s.len() && !s.is_char_boundary(idx) {
        idx += 1;
    }
    idx
}
