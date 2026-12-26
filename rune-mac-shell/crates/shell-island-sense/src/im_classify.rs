//! Pure metadata classification, unread-count parsing, and OTP masking helpers for IM windows
//! and Windows Push Notifications.

use shell_island_core::ImAppKind;

const MAX_PREVIEW_CHARS: usize = 48;

/// Classifies a top-level Win32 window into an [`ImAppKind`] strictly from its class name
/// and window title metadata (excluding browsers and login dialogs).
pub fn classify_im_window(class_name: &str, title: &str) -> Option<ImAppKind> {
    let class_trim = class_name.trim();
    let title_trim = title.trim();
    let class_low = class_trim.to_ascii_lowercase();
    let title_low = title_trim.to_ascii_lowercase();

    if is_browser_title(&title_low) || class_low.contains("login") {
        return None;
    }

    // Check WeCom before WeChat so "企业微信" is never misclassified as WeChat.
    if class_low.contains("wework")
        || class_low.contains("wecom")
        || title_trim.contains("企业微信")
        || title_low.contains("wecom")
        || title_low.contains("wxwork")
    {
        return Some(ImAppKind::WeCom);
    }

    if class_trim == "WeChatMainWndForPC"
        || class_trim == "ChatWnd"
        || class_low.starts_with("mmui::main")
        || (class_low.starts_with("wechat") && !class_low.contains("tray"))
        || ((class_low.starts_with("qt") || class_low.starts_with("mmui"))
            && (title_trim.starts_with("微信") || title_low.starts_with("wechat")))
    {
        return Some(ImAppKind::WeChat);
    }

    if class_trim == "StandardFrame_DingTalk"
        || class_low.contains("dingtalk")
        || (is_electron_like_class(&class_low)
            && (title_trim.contains("钉钉") || title_low.contains("dingtalk")))
    {
        return Some(ImAppKind::DingTalk);
    }

    if class_low.contains("feishu")
        || class_low.contains("lark")
        || (is_electron_like_class(&class_low)
            && (title_trim.contains("飞书")
                || title_low.contains("feishu")
                || title_low.contains("lark")))
    {
        return Some(ImAppKind::Feishu);
    }

    if !is_non_im_qq_text(&title_low)
        && (class_trim == "TXGuiFoundation"
            || (is_electron_like_class(&class_low)
                && (title_low == "qq"
                    || title_low.starts_with("qq ")
                    || title_low.starts_with("qq(")
                    || title_low.starts_with("qq（")
                    || title_low.contains(" - qq"))))
    {
        return Some(ImAppKind::Qq);
    }

    None
}

/// Classifies a top-level Win32 window into an [`ImAppKind`] using window class, title,
/// and process executable basename (e.g. `Weixin.exe`, `QQ.exe`, `TIM.exe`, `Feishu.exe`),
/// while filtering out helper, login, tray, tooltip, toast, splash, and empty-title windows.
pub fn classify_im_window_with_exe(
    class_name: &str,
    title: &str,
    exe_name: &str,
) -> Option<ImAppKind> {
    let class_low = class_name.trim().to_ascii_lowercase();
    if is_non_main_im_window_class(&class_low) {
        return None;
    }
    let exe_trim = exe_name.trim();
    let exe_low = exe_trim.to_ascii_lowercase();
    if !exe_low.is_empty() && is_non_im_qq_text(&exe_low) {
        return None;
    }
    if let Some(app) = classify_im_window(class_name, title) {
        // `TXGuiFoundation` is shared by Tencent sibling apps (e.g. `QQMusic.exe`). When we know
        // the owning executable name, require it to be `QQ.exe` / `TIM.exe` before accepting Qq.
        if app == ImAppKind::Qq
            && !exe_trim.is_empty()
            && classify_im_exe_name(exe_trim) != Some(ImAppKind::Qq)
        {
            return None;
        }
        return Some(app);
    }

    let title_trim = title.trim();
    if title_trim.is_empty() {
        return None;
    }
    let title_low = title_trim.to_ascii_lowercase();
    if is_browser_title(&title_low) {
        return None;
    }

    classify_im_exe_name(exe_name)
}

pub(crate) fn classify_im_exe_name(exe_name: &str) -> Option<ImAppKind> {
    let base = exe_name
        .trim()
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match base.as_str() {
        "wxwork.exe" | "wework.exe" | "wecom.exe" => Some(ImAppKind::WeCom),
        "weixin.exe" | "wechat.exe" => Some(ImAppKind::WeChat),
        "qq.exe" | "tim.exe" => Some(ImAppKind::Qq),
        "feishu.exe" | "lark.exe" => Some(ImAppKind::Feishu),
        "dingtalk.exe" => Some(ImAppKind::DingTalk),
        _ => None,
    }
}

pub(crate) fn is_non_main_im_window_class(class_low: &str) -> bool {
    class_low.contains("login")
        || class_low.contains("tray")
        || class_low.contains("tooltip")
        || class_low.contains("toast")
        || class_low.contains("splash")
}

/// Maps a WPN `app_id` (AUMID / executable / display name) and optional `title`/`app_name`
/// to an [`ImAppKind`].
pub fn classify_im_app_id(app_id: &str, title: &str) -> Option<ImAppKind> {
    let id_low = app_id.trim().to_ascii_lowercase();
    let title_low = title.trim().to_ascii_lowercase();

    if is_browser_app_id(&id_low) {
        return None;
    }

    // Check WeCom before WeChat so "企业微信" is never misclassified as WeChat.
    if id_low.contains("wework")
        || id_low.contains("wxwork")
        || id_low.contains("wecom")
        || app_id.contains("企业微信")
        || (!is_browser_title(&title_low)
            && (title_low.contains("wework")
                || title_low.contains("wxwork")
                || title_low.contains("wecom")
                || title.contains("企业微信")))
    {
        return Some(ImAppKind::WeCom);
    }

    if id_low.contains("wechat")
        || id_low.contains("weixin")
        || app_id.contains("微信")
        || (!is_browser_title(&title_low)
            && (title_low.contains("wechat")
                || title_low.contains("weixin")
                || title.contains("微信")))
    {
        return Some(ImAppKind::WeChat);
    }

    if id_low.contains("feishu")
        || id_low.contains("lark")
        || id_low.contains("bytedance.feishu")
        || app_id.contains("飞书")
        || (!is_browser_title(&title_low)
            && (title_low.contains("feishu")
                || contains_ascii_word(&title_low, "lark")
                || title.contains("飞书")))
    {
        return Some(ImAppKind::Feishu);
    }

    if id_low.contains("dingtalk")
        || id_low.contains("alibaba.dingtalk")
        || app_id.contains("钉钉")
        || (!is_browser_title(&title_low)
            && (title_low.contains("dingtalk") || title.contains("钉钉")))
    {
        return Some(ImAppKind::DingTalk);
    }

    if !is_non_im_qq_text(&id_low) && !is_non_im_qq_text(&title_low) {
        let id_is_qq = id_low.contains("tencent.qq")
            || id_low.contains("tencent.tim")
            || id_low.contains("qq.exe")
            || id_low.contains("tim.exe")
            || id_low.contains("qqnt")
            || contains_ascii_word(&id_low, "qq");
        let title_is_qq = !is_browser_title(&title_low)
            && (title_low.contains("qqnt")
                || title_low.contains("qq.exe")
                || title_low.contains("tim.exe")
                || contains_ascii_word(&title_low, "qq"));
        if id_is_qq || title_is_qq {
            return Some(ImAppKind::Qq);
        }
    }

    None
}

fn contains_ascii_word(haystack_low: &str, word_low: &str) -> bool {
    haystack_low
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|token| token == word_low)
}

fn is_browser_app_id(id_low: &str) -> bool {
    id_low.contains("chrome.exe")
        || id_low.contains("msedge.exe")
        || id_low.contains("firefox.exe")
        || id_low.contains("brave.exe")
        || id_low.contains("vivaldi.exe")
        || id_low.contains("google.chrome")
        || id_low.contains("microsoft.microsoftedge")
}

fn is_non_im_qq_text(text_low: &str) -> bool {
    text_low.contains("qqmusic")
        || text_low.contains("qq_music")
        || text_low.contains("qq-music")
        || text_low.contains("qmusic")
        || text_low.contains("qq音乐")
        || text_low.contains("qqbrowser")
        || text_low.contains("qq浏览器")
        || text_low.contains("qqmail")
        || text_low.contains("qq邮箱")
        || text_low.contains("qqplayer")
        || text_low.contains("qq影音")
        || text_low.contains("qqpinyin")
        || text_low.contains("qq输入法")
        || text_low.contains("qqgame")
        || text_low.contains("qq游戏")
        || text_low.contains("qqpcmgr")
        || text_low.contains("qq电脑管家")
        || text_low.contains("qqlive")
        || text_low.contains("腾讯视频")
}

/// Extracts an unread badge number embedded in a window title such as `"微信 (3)"`,
/// `"[12] 飞书"`, or `"钉钉（99+）"`.
pub fn extract_unread_count_from_title(title: &str) -> u32 {
    for (open, close) in [('(', ')'), ('（', '）'), ('[', ']'), ('【', '】')] {
        let mut rest = title;
        while let Some((_, after_open)) = rest.split_once(open) {
            let Some((inside, after_close)) = after_open.split_once(close) else {
                break;
            };
            let cleaned = inside.trim().trim_end_matches('+');
            if !cleaned.is_empty()
                && cleaned.bytes().all(|b| b.is_ascii_digit())
                && let Ok(count) = cleaned.parse::<u32>()
                && count > 0
            {
                return count;
            }
            rest = after_close;
        }
    }
    0
}

/// Masks 4–8 digit verification-code sequences inside notification preview text so OTP codes
/// are never leaked in plain text inside IM micro-alerts.
pub fn mask_verification_codes(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            let len = i - start;
            let prev_alnum = start > 0 && chars[start - 1].is_ascii_alphanumeric();
            let next_alnum = i < chars.len() && chars[i].is_ascii_alphanumeric();
            if (4..=8).contains(&len) && !prev_alnum && !next_alnum {
                for _ in 0..len {
                    out.push('*');
                }
            } else {
                for &c in &chars[start..i] {
                    out.push(c);
                }
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

pub(crate) fn sanitize_notification_preview(body: &str) -> Option<String> {
    let compact: String = body.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.is_empty() {
        return None;
    }
    let masked = mask_verification_codes(&compact);
    Some(truncate_chars(&masked, MAX_PREVIEW_CHARS))
}

pub(crate) fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let taken: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{taken}…")
    } else {
        taken
    }
}

pub(crate) fn is_browser_title(title_low: &str) -> bool {
    title_low.contains("google chrome")
        || title_low.contains("microsoft edge")
        || title_low.contains("mozilla firefox")
        || title_low.contains("brave")
        || title_low.contains("vivaldi")
}

fn is_electron_like_class(class_low: &str) -> bool {
    class_low.starts_with("chrome_widgetwin") || class_low.starts_with("qt")
}

pub(crate) fn entry_id_for_window(app: ImAppKind, hwnd: isize) -> String {
    format!("{}:{hwnd}", app_key(app))
}

pub(crate) const fn app_key(app: ImAppKind) -> &'static str {
    match app {
        ImAppKind::WeChat => "wechat",
        ImAppKind::Qq => "qq",
        ImAppKind::Feishu => "feishu",
        ImAppKind::DingTalk => "dingtalk",
        ImAppKind::WeCom => "wecom",
    }
}

pub(crate) fn extract_account_suffix(title: &str, app: ImAppKind) -> Option<String> {
    let cleaned = strip_unread_brackets(title);
    for sep in [" - ", " — ", " | "] {
        if let Some((left, right)) = cleaned.split_once(sep) {
            let l = left.trim();
            let r = right.trim();
            let app_name = app.display_name();
            if l.eq_ignore_ascii_case(app_name) && !r.is_empty() {
                return Some(truncate_chars(r, 16));
            }
            if r.eq_ignore_ascii_case(app_name) && !l.is_empty() {
                return Some(truncate_chars(l, 16));
            }
        }
    }
    None
}

fn strip_unread_brackets(title: &str) -> String {
    let mut out = title.trim().to_owned();
    for (open, close) in [('(', ')'), ('（', '）'), ('[', ']'), ('【', '】')] {
        while let Some(start) = out.find(open) {
            let Some(rel_end) = out[start..].find(close) else {
                break;
            };
            let end = start + rel_end + close.len_utf8();
            let inside = out[start + open.len_utf8()..start + rel_end]
                .trim()
                .trim_end_matches('+');
            if !inside.is_empty() && inside.bytes().all(|b| b.is_ascii_digit()) {
                out.replace_range(start..end, "");
            } else {
                break;
            }
        }
    }
    out.trim().to_owned()
}
