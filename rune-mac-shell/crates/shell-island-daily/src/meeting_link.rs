//! Whitelisted HTTPS online meeting URL detection & extraction.
//!
//! Only accepts known conference providers over `https://` without userinfo or custom ports,
//! ignoring lookalike domains, help pages, and non-join links.

/// Validates whether `raw` is a whitelisted HTTPS online meeting URL (Tencent/VooV, Feishu/Lark,
/// DingTalk, Microsoft Teams, Zoom, Google Meet, Webex). Rejects `http://`, embedded userinfo,
/// custom ports, lookalike domains, and non-join pages.
pub fn is_supported_meeting_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.len() <= 8
        || !trimmed
            .get(..8)
            .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
    {
        return false;
    }
    let Ok(uri) = trimmed.parse::<ureq::http::Uri>() else {
        return false;
    };
    if uri
        .scheme_str()
        .is_none_or(|s| !s.eq_ignore_ascii_case("https"))
    {
        return false;
    }
    let Some(authority) = uri.authority() else {
        return false;
    };
    if authority.as_str().contains('@') || authority.port().is_some() {
        return false;
    }
    let host = authority.host().to_ascii_lowercase();
    let path = uri.path();
    let under = |domain: &str| {
        host == domain
            || host
                .strip_suffix(domain)
                .is_some_and(|head| head.ends_with('.'))
    };
    let starts = |prefixes: &[&str]| {
        prefixes
            .iter()
            .any(|prefix| path.len() > prefix.len() && path.starts_with(prefix))
    };

    match host.as_str() {
        "meeting.tencent.com" | "voovmeeting.com" | "www.voovmeeting.com" | "wemeet.qq.com" => {
            starts(&["/dm/", "/dw/", "/s/", "/p/", "/j/"])
        }
        "vc.feishu.cn" | "vc.larksuite.com" => starts(&["/j/"]),
        "meetings.feishu.cn" | "meetings.larksuite.com" => path.len() > 1,
        "meeting.dingtalk.com" | "n.dingtalk.com" => path.len() > 1,
        "teams.microsoft.com" | "teams.live.com" => starts(&["/l/meetup-join/", "/meet/"]),
        "meet.google.com" => path.len() > 1,
        _ if under("zoom.us") || under("zoom.com.cn") => starts(&["/j/", "/w/", "/my/", "/s/"]),
        _ if under("webex.com") => starts(&["/meet/"]) || path.ends_with("/j.php"),
        _ => false,
    }
}

/// Extracts the first whitelisted HTTPS online meeting URL (Tencent Meeting / VooV, Feishu / Lark,
/// DingTalk, Teams, Zoom, Google Meet, Webex) from free-form event text.
pub fn extract_meeting_url(text: &str) -> Option<String> {
    let mut offset = 0usize;
    let bytes = text.as_bytes();
    while offset < bytes.len() {
        let rest = &text[offset..];
        let Some(pos) = find_https_prefix_ci(rest) else {
            break;
        };
        let slice = &rest[pos..];
        let end = slice
            .find(|c: char| {
                c.is_whitespace()
                    || matches!(
                        c,
                        '"' | '\'' | '<' | '>' | ')' | ']' | '}' | '，' | '。' | '；'
                    )
            })
            .unwrap_or(slice.len());
        let raw_hit = &slice[..end];
        let normalized = raw_hit.replace("&amp;", "&");
        let candidate = normalized.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*']);
        if is_supported_meeting_url(candidate) {
            return Some(candidate.to_owned());
        }
        offset += pos + end.max(1);
    }
    None
}

fn find_https_prefix_ci(haystack: &str) -> Option<usize> {
    let b = haystack.as_bytes();
    if b.len() < 8 {
        return None;
    }
    for i in 0..=b.len() - 8 {
        if b[i..i + 8].eq_ignore_ascii_case(b"https://") {
            return Some(i);
        }
    }
    None
}
