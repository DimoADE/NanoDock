//! Strictly read-only local client cache & encrypted session adapters for 9 AI providers.
//!
//! Safety invariant: adapters in this module NEVER create, modify, or delete any file owned
//! by third-party desktop/CLI clients (`Claude`, `Codex`, `Antigravity`, `Kiro`, etc.).

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use shell_island_core::{AiProviderKind, AiQuotaBar, AiQuotaEntry};

use crate::adapter::{
    AiQuotaAdapter, QuotaQueryContext, build_error_entry, build_quota_entry, format_duration_secs,
    format_reset_countdown, format_thousands, http_get_json, parse_reset_value,
};
use crate::providers::antigravity_cli::{
    agy_group_selector_for_account, fetch_agy_usage_cached, parse_agy_usage_json,
};
use crate::providers::local_probe::{
    build_window_bars, parse_claude_limits_array, parse_claude_plan_usage_history,
    probe_claude_local_dir, probe_codex_local_dir,
};

/// Normalized quota data parsed from a local client cache file or encrypted session response.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedLocalQuota {
    pub primary_remaining_01: Option<f32>,
    pub primary_text: String,
    pub secondary_text: String,
    pub reset_countdown_text: String,
    pub quota_bars: Vec<AiQuotaBar>,
}

fn env_dir(primary: &str, fallback: Option<&str>) -> Option<PathBuf> {
    std::env::var_os(primary)
        .or_else(|| fallback.and_then(std::env::var_os))
        .map(PathBuf::from)
}

fn build_candidate_paths(
    override_path: Option<&Path>,
    home_rels: &[&[&str]],
    appdata_rels: &[&[&str]],
    localappdata_rels: &[&[&str]],
) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(p) = override_path {
        out.push(p.to_path_buf());
    }
    let append = |out: &mut Vec<PathBuf>, base: Option<PathBuf>, rels: &[&[&str]]| {
        if let Some(root) = base {
            for parts in rels {
                let mut full = root.clone();
                for seg in *parts {
                    full.push(seg);
                }
                out.push(full);
            }
        }
    };
    append(&mut out, env_dir("USERPROFILE", Some("HOME")), home_rels);
    append(&mut out, env_dir("APPDATA", None), appdata_rels);
    append(&mut out, env_dir("LOCALAPPDATA", None), localappdata_rels);
    out
}

fn read_first_existing_json(paths: &[PathBuf]) -> Result<Option<Value>, String> {
    for path in paths {
        if !path.is_file() {
            continue;
        }
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("无法只读访问缓存 {}: {e}", path.display()))?;
        let parsed = serde_json::from_str::<Value>(&raw)
            .map_err(|e| format!("本地缓存 JSON 解析失败 ({}): {e}", path.display()))?;
        return Ok(Some(parsed));
    }
    Ok(None)
}

fn value_f64(v: &Value) -> Option<f64> {
    if let Some(n) = v.as_f64() {
        return n.is_finite().then_some(n);
    }
    v.as_str()
        .and_then(|s| s.trim().trim_end_matches('%').replace(',', "").parse().ok())
        .filter(|n: &f64| n.is_finite())
}

fn norm_ratio(raw: f64, is_used: bool) -> f32 {
    let frac = if raw > 1.0 { raw / 100.0 } else { raw };
    let rem = if is_used { 1.0 - frac } else { frac };
    rem.clamp(0.0, 1.0) as f32
}

fn check_session_expired(value: &Value, provider: AiProviderKind) -> Result<(), String> {
    let name = provider.display_name();
    if value.get("expired").and_then(Value::as_bool) == Some(true)
        || value.get("logged_in").and_then(Value::as_bool) == Some(false)
        || value.get("authenticated").and_then(Value::as_bool) == Some(false)
    {
        return Err(format!("{name} 登录态已过期或未登录，请重新登录客户端"));
    }
    if let Some(status) = value.get("status").and_then(Value::as_str)
        && matches!(
            status.trim().to_ascii_lowercase().as_str(),
            "expired" | "unauthenticated" | "logged_out"
        )
    {
        return Err(format!("{name} 会话已过期，请刷新登录态"));
    }
    if value.get("code").and_then(Value::as_i64) == Some(401) {
        return Err(format!("{name} 鉴权失效 (401)，请更新加密会话凭据"));
    }
    Ok(())
}

fn extract_window_remaining(obj: &Value) -> Option<f32> {
    if let Some(pct) = obj
        .get("remaining_pct")
        .or_else(|| obj.get("remaining_percent"))
        .or_else(|| obj.get("remaining_ratio"))
        .and_then(value_f64)
    {
        return Some(norm_ratio(pct, false));
    }
    if let Some(used_pct) = obj
        .get("utilization")
        .or_else(|| obj.get("used_percentage"))
        .or_else(|| obj.get("used_percent"))
        .or_else(|| obj.get("used_pct"))
        .or_else(|| obj.get("percent"))
        .and_then(value_f64)
    {
        return Some(norm_ratio(used_pct, true));
    }
    let limit = obj
        .get("limit")
        .or_else(|| obj.get("total"))
        .and_then(value_f64)
        .filter(|&l| l > 0.0)?;
    if let Some(rem) = obj.get("remaining").and_then(value_f64) {
        return Some((rem / limit).clamp(0.0, 1.0) as f32);
    }
    let used = obj.get("used").and_then(value_f64)?;
    Some(((limit - used) / limit).clamp(0.0, 1.0) as f32)
}

fn find_reset_text(value: &Value, now_unix_secs: i64) -> String {
    for key in ["resets_at", "reset_at", "next_reset_at", "next_reset_unix"] {
        if let Some(ts) = value.get(key).and_then(parse_reset_value) {
            return format_reset_countdown(ts, now_unix_secs);
        }
    }
    if let Some(secs) = value
        .get("resets_in_seconds")
        .or_else(|| value.get("reset_after_seconds"))
        .and_then(value_f64)
        .filter(|&s| s > 0.0)
    {
        return format_duration_secs(secs.round() as i64);
    }
    String::new()
}

fn join_window_secondary(
    weekly: Option<f32>,
    plan: Option<&str>,
    fallback_prefix: &str,
) -> String {
    let weekly_text = weekly.map(|r| format!("周额度 {}%", (r * 100.0).round() as u32));
    match (weekly_text, plan) {
        (Some(w), Some(p)) => format!("{w} · {p}"),
        (Some(w), None) => w,
        (None, Some(p)) => format!("{fallback_prefix} {p}"),
        (None, None) => String::new(),
    }
}

/// Parses Claude Desktop / Claude Code local subscription usage cache JSON, statusline
/// snapshots, or `plan-usage-history.json`. Historical token/session stats are ignored.
pub fn parse_claude_cache_json(
    value: &Value,
    now_unix_secs: i64,
) -> Result<ParsedLocalQuota, String> {
    check_session_expired(value, AiProviderKind::Claude)?;
    let limits_root = value.get("rate_limits").unwrap_or(value);
    let five_hour = limits_root
        .get("five_hour")
        .or_else(|| limits_root.get("session"))
        .unwrap_or(limits_root);
    if let Some(ratio) = extract_window_remaining(five_hour) {
        let reset = find_reset_text(five_hour, now_unix_secs);
        let reset = if reset.is_empty() {
            find_reset_text(limits_root, now_unix_secs)
        } else {
            reset
        };
        let reset = if reset.is_empty() {
            find_reset_text(value, now_unix_secs)
        } else {
            reset
        };
        let weekly_obj = limits_root
            .get("seven_day")
            .or_else(|| limits_root.get("weekly"));
        let weekly = weekly_obj.and_then(extract_window_remaining);
        let weekly_reset = weekly_obj
            .map(|w| find_reset_text(w, now_unix_secs))
            .unwrap_or_default();
        let plan = value
            .get("plan")
            .or_else(|| value.get("tier"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let quota_bars = if let Some(w) = weekly {
            build_window_bars(Some((ratio, reset.clone())), Some((w, weekly_reset)))
        } else {
            Vec::new()
        };

        return Ok(ParsedLocalQuota {
            primary_remaining_01: Some(ratio),
            primary_text: format!("5h 剩余 {}%", (ratio * 100.0).round() as u32),
            secondary_text: join_window_secondary(weekly, plan, "Claude"),
            reset_countdown_text: reset,
            quota_bars,
        });
    }

    if let Some(parsed) = parse_claude_limits_array(value, now_unix_secs) {
        return Ok(parsed);
    }
    if let Some(parsed) = parse_claude_plan_usage_history(value, now_unix_secs) {
        return Ok(parsed);
    }
    Err("Claude 本地缓存缺少 5h/周套餐额度字段".to_owned())
}

/// Parses local `~/.codex` subscription rate-limit / quota cache JSON.
/// Historical session counts, token totals, and model metadata without quota ratios are ignored.
pub fn parse_codex_cache_json(
    value: &Value,
    now_unix_secs: i64,
) -> Result<ParsedLocalQuota, String> {
    check_session_expired(value, AiProviderKind::Codex)?;
    let limits = value
        .get("rate_limits")
        .or_else(|| value.get("payload").and_then(|p| p.get("rate_limits")))
        .unwrap_or(value);
    let primary = limits.get("primary").unwrap_or(limits);
    if let Some(ratio) = extract_window_remaining(primary) {
        let reset = find_reset_text(primary, now_unix_secs);
        let reset = if reset.is_empty() {
            find_reset_text(limits, now_unix_secs)
        } else {
            reset
        };
        let reset = if reset.is_empty() {
            find_reset_text(value, now_unix_secs)
        } else {
            reset
        };
        let secondary_obj = limits.get("secondary");
        let weekly = secondary_obj.and_then(extract_window_remaining);
        let weekly_reset = secondary_obj
            .map(|w| find_reset_text(w, now_unix_secs))
            .unwrap_or_default();
        let plan = value
            .get("plan_type")
            .or_else(|| value.get("plan"))
            .or_else(|| limits.get("plan_type"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let quota_bars = if let Some(w) = weekly {
            build_window_bars(Some((ratio, reset.clone())), Some((w, weekly_reset)))
        } else {
            Vec::new()
        };

        return Ok(ParsedLocalQuota {
            primary_remaining_01: Some(ratio),
            primary_text: format!("5h 剩余 {}%", (ratio * 100.0).round() as u32),
            secondary_text: join_window_secondary(weekly, plan, "Codex"),
            reset_countdown_text: reset,
            quota_bars,
        });
    }

    Err("Codex 本地缓存缺少套餐额度比率字段".to_owned())
}

/// Parses local Antigravity CLI state & quota cache JSON.
pub fn parse_antigravity_cache_json(
    value: &Value,
    now_unix_secs: i64,
) -> Result<ParsedLocalQuota, String> {
    check_session_expired(value, AiProviderKind::Antigravity)?;
    let plan = value
        .get("plan")
        .or_else(|| value.get("tier"))
        .and_then(Value::as_str)
        .unwrap_or("Antigravity");

    if let Some(rem) = value.get("credits_remaining").and_then(value_f64) {
        let total = value.get("credits_total").and_then(value_f64);
        let ratio = total
            .filter(|&t| t > 0.0)
            .map(|t| (rem / t).clamp(0.0, 1.0) as f32);
        let secondary = match total {
            Some(t) => format!("总额度 {} · {plan}", format_thousands(t.round() as i64)),
            None => plan.to_owned(),
        };
        return Ok(ParsedLocalQuota {
            primary_remaining_01: ratio,
            primary_text: format!("剩余 {} 积分", format_thousands(rem.round() as i64)),
            secondary_text: secondary,
            reset_countdown_text: find_reset_text(value, now_unix_secs),
            quota_bars: Vec::new(),
        });
    }

    if let Some(models) = value.get("models").and_then(Value::as_array) {
        let mut lowest: Option<(f32, String)> = None;
        for m in models {
            if let Some(r) = extract_window_remaining(m)
                && lowest.as_ref().is_none_or(|(best, _)| r < *best)
            {
                lowest = Some((r, find_reset_text(m, now_unix_secs)));
            }
        }
        if let Some((ratio, reset)) = lowest {
            let reset_final = if reset.is_empty() {
                find_reset_text(value, now_unix_secs)
            } else {
                reset
            };
            return Ok(ParsedLocalQuota {
                primary_remaining_01: Some(ratio),
                primary_text: format!("额度剩余 {}%", (ratio * 100.0).round() as u32),
                secondary_text: plan.to_owned(),
                reset_countdown_text: reset_final,
                quota_bars: Vec::new(),
            });
        }
    }

    let ratio = extract_window_remaining(value)
        .ok_or_else(|| "Antigravity 本地缓存缺少可用额度字段".to_owned())?;
    Ok(ParsedLocalQuota {
        primary_remaining_01: Some(ratio),
        primary_text: format!("额度剩余 {}%", (ratio * 100.0).round() as u32),
        secondary_text: plan.to_owned(),
        reset_countdown_text: find_reset_text(value, now_unix_secs),
        quota_bars: Vec::new(),
    })
}

/// Parses Kiro local login cache and Vibe/Spec credit breakdown.
pub fn parse_kiro_cache_json(
    value: &Value,
    now_unix_secs: i64,
) -> Result<ParsedLocalQuota, String> {
    check_session_expired(value, AiProviderKind::Kiro)?;
    let vibe = value.get("vibe_credits").and_then(value_f64);
    let spec = value.get("spec_credits").and_then(value_f64);
    let bonus = value.get("bonus_credits").and_then(value_f64);

    let remaining = value
        .get("credits_remaining")
        .or_else(|| value.get("remaining"))
        .and_then(value_f64)
        .or_else(|| match (vibe, spec) {
            (Some(v), Some(s)) => Some(v + s + bonus.unwrap_or(0.0)),
            (Some(v), None) => Some(v + bonus.unwrap_or(0.0)),
            (None, Some(s)) => Some(s + bonus.unwrap_or(0.0)),
            (None, None) => None,
        })
        .ok_or_else(|| "Kiro 本地缓存缺少点数明细字段".to_owned())?;
    let limit = value
        .get("credits_limit")
        .or_else(|| value.get("limit"))
        .or_else(|| value.get("total"))
        .and_then(value_f64);
    let ratio = limit
        .filter(|&l| l > 0.0)
        .map(|l| (remaining / l).clamp(0.0, 1.0) as f32);

    let primary_text = match limit {
        Some(l) => format!(
            "剩余 {} / {} 点",
            format_thousands(remaining.round() as i64),
            format_thousands(l.round() as i64)
        ),
        None => format!("剩余 {} 点", format_thousands(remaining.round() as i64)),
    };
    let mut parts = Vec::new();
    if let Some(v) = vibe {
        parts.push(format!("Vibe {}", format_thousands(v.round() as i64)));
    }
    if let Some(s) = spec {
        parts.push(format!("Spec {}", format_thousands(s.round() as i64)));
    }
    if let Some(b) = bonus.filter(|&b| b > 0.0) {
        parts.push(format!("赠送 {}", format_thousands(b.round() as i64)));
    }
    let secondary = if parts.is_empty() {
        "Kiro 本地点数缓存".to_owned()
    } else {
        parts.join(" · ")
    };

    Ok(ParsedLocalQuota {
        primary_remaining_01: ratio,
        primary_text,
        secondary_text: secondary,
        reset_countdown_text: find_reset_text(value, now_unix_secs),
        quota_bars: Vec::new(),
    })
}

/// Parses generic local cache or encrypted-session JSON for Kimi / WorkBuddy / Doubao / Gemini / GrokBot.
pub fn parse_generic_session_quota(
    provider: AiProviderKind,
    value: &Value,
    now_unix_secs: i64,
) -> Result<ParsedLocalQuota, String> {
    check_session_expired(value, provider)?;
    let data = value.get("data").unwrap_or(value);
    check_session_expired(data, provider)?;

    let name = provider.display_name();
    if let Some(ratio) = extract_window_remaining(data) {
        let plan = data
            .get("plan")
            .or_else(|| data.get("tier"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let secondary = match plan {
            Some(p) => format!("{name} · {p}"),
            None => format!("{name} 额度正常"),
        };
        return Ok(ParsedLocalQuota {
            primary_remaining_01: Some(ratio),
            primary_text: format!("剩余 {}%", (ratio * 100.0).round() as u32),
            secondary_text: secondary,
            reset_countdown_text: find_reset_text(data, now_unix_secs),
            quota_bars: Vec::new(),
        });
    }

    if let Some(rem) = data
        .get("remaining")
        .or_else(|| data.get("credits"))
        .or_else(|| data.get("balance"))
        .and_then(value_f64)
    {
        return Ok(ParsedLocalQuota {
            primary_remaining_01: None,
            primary_text: format!("剩余 {}", format_thousands(rem.round() as i64)),
            secondary_text: format!("{name} 账户余额"),
            reset_countdown_text: find_reset_text(data, now_unix_secs),
            quota_bars: Vec::new(),
        });
    }
    Err(format!("{name} 响应缺少可识别的额度或余额字段"))
}

fn entry_from_local_result(
    ctx: &QuotaQueryContext<'_>,
    parsed: Result<ParsedLocalQuota, String>,
    err_summary: &str,
) -> AiQuotaEntry {
    match parsed {
        Ok(q) => {
            let mut entry = build_quota_entry(
                ctx,
                q.primary_remaining_01,
                q.primary_text,
                q.secondary_text,
                q.reset_countdown_text,
            );
            entry.quota_bars = q.quota_bars;
            entry
        }
        Err(err) => build_error_entry(ctx, err_summary, err),
    }
}

fn fetch_readonly_cache<F>(
    ctx: &QuotaQueryContext<'_>,
    candidates: &[PathBuf],
    missing_hint: &str,
    parser: F,
) -> AiQuotaEntry
where
    F: Fn(&Value, i64) -> Result<ParsedLocalQuota, String>,
{
    match read_first_existing_json(candidates) {
        Ok(Some(json)) => entry_from_local_result(ctx, parser(&json, ctx.now_unix_secs), "状态异常"),
        Ok(None) => build_error_entry(ctx, "未检测到本地缓存", missing_hint),
        Err(err) => build_error_entry(ctx, "缓存读取失败", err),
    }
}

fn fetch_local_or_encrypted_session(
    ctx: &QuotaQueryContext<'_>,
    candidates: &[PathBuf],
    missing_hint: &str,
) -> AiQuotaEntry {
    match read_first_existing_json(candidates) {
        Ok(Some(json)) => {
            return entry_from_local_result(
                ctx,
                parse_generic_session_quota(ctx.account.provider, &json, ctx.now_unix_secs),
                "登录态异常",
            );
        }
        Err(err) => return build_error_entry(ctx, "缓存读取失败", err),
        Ok(None) => {}
    }

    let Some(endpoint) = ctx
        .account
        .custom_endpoint
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return build_error_entry(ctx, "未登录 / 未配置", missing_hint);
    };

    let name = ctx.account.provider.display_name();
    let secret = match ctx.credentials.load_secret(&ctx.account.account_id) {
        Ok(Some(sec)) if !sec.is_empty() => sec,
        Ok(_) => {
            return build_error_entry(
                ctx,
                "未导入加密会话",
                format!("{name} 尚未配置 DPAPI 加密会话 Cookie 或 Token"),
            );
        }
        Err(err) => return build_error_entry(ctx, "凭据解密失败", err),
    };

    let mut headers: Vec<(String, String)> = Vec::new();
    if let Some(token) = secret.bearer_or_key() {
        headers.push(("Authorization".to_owned(), format!("Bearer {token}")));
    }
    if let Some(cookie) = secret.cookie_value() {
        headers.push(("Cookie".to_owned(), cookie.to_owned()));
    }
    for (k, v) in &secret.extra_headers {
        if !k.trim().is_empty() {
            headers.push((k.trim().to_owned(), v.trim().to_owned()));
        }
    }
    let header_refs: Vec<(&str, &str)> = headers
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();

    let (status, json) = match http_get_json(endpoint, &header_refs, false) {
        Ok(resp) => resp,
        Err(err) => return build_error_entry(ctx, "请求失败", err),
    };
    if status == 401 || status == 403 {
        return build_error_entry(
            ctx,
            "会话已过期",
            format!("{name} 返回 HTTP {status}，请刷新客户端登录并重新导入加密会话"),
        );
    }
    if status >= 400 {
        return build_error_entry(ctx, "接口异常", format!("{name} 接口返回 HTTP {status}"));
    }
    entry_from_local_result(
        ctx,
        parse_generic_session_quota(ctx.account.provider, &json, ctx.now_unix_secs),
        "解析失败",
    )
}

macro_rules! define_local_adapter {
    (readonly $doc:literal, $name:ident, $kind:expr, $home:expr, $app:expr, $local:expr, $hint:literal, $parser:path) => {
        #[doc = $doc]
        #[derive(Debug, Default)]
        pub struct $name;
        impl AiQuotaAdapter for $name {
            fn provider(&self) -> AiProviderKind { $kind }
            fn fetch_quota(&self, ctx: &QuotaQueryContext<'_>) -> AiQuotaEntry {
                let paths = build_candidate_paths(ctx.account.local_cache_override.as_deref(), $home, $app, $local);
                fetch_readonly_cache(ctx, &paths, $hint, $parser)
            }
        }
    };
    (session $doc:literal, $name:ident, $kind:expr, $home:expr, $app:expr, $local:expr, $hint:literal) => {
        #[doc = $doc]
        #[derive(Debug, Default)]
        pub struct $name;
        impl AiQuotaAdapter for $name {
            fn provider(&self) -> AiProviderKind { $kind }
            fn fetch_quota(&self, ctx: &QuotaQueryContext<'_>) -> AiQuotaEntry {
                let paths = build_candidate_paths(ctx.account.local_cache_override.as_deref(), $home, $app, $local);
                fetch_local_or_encrypted_session(ctx, &paths, $hint)
            }
        }
    };
}

fn claude_candidate_paths() -> Vec<PathBuf> {
    build_candidate_paths(
        None,
        &[
            &[".claude", "daozai-usage.json"],
            &[".claude", "usage_cache.json"],
            &[".claude", "statusline.json"],
        ],
        &[
            &["Claude", "plan-usage-history.json"],
            &["Claude", "usage_snapshot.json"],
        ],
        &[&["Claude", "plan-usage-history.json"]],
    )
}

fn codex_candidate_paths() -> Vec<PathBuf> {
    build_candidate_paths(
        None,
        &[&[".codex", "quota.json"], &[".codex", "usage.json"]],
        &[],
        &[],
    )
}

fn read_first_parseable_json<F>(
    paths: &[PathBuf],
    now_unix_secs: i64,
    parser: F,
) -> (Option<ParsedLocalQuota>, Option<String>)
where
    F: Fn(&Value, i64) -> Result<ParsedLocalQuota, String>,
{
    let mut last_err: Option<String> = None;
    for path in paths {
        if !path.is_file() {
            continue;
        }
        let raw = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) => {
                last_err = Some(format!("无法只读访问缓存 {}: {e}", path.display()));
                continue;
            }
        };
        let stripped = raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&raw);
        let parsed = match serde_json::from_slice::<Value>(stripped) {
            Ok(val) => val,
            Err(e) => {
                last_err = Some(format!("本地缓存 JSON 解析失败 ({}): {e}", path.display()));
                continue;
            }
        };
        match parser(&parsed, now_unix_secs) {
            Ok(quota) => return (Some(quota), None),
            Err(err) => last_err = Some(err),
        }
    }
    (None, last_err)
}

fn claude_home_dir() -> Option<PathBuf> {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| env_dir("USERPROFILE", Some("HOME")).map(|h| h.join(".claude")))
}

fn codex_home_dir() -> Option<PathBuf> {
    std::env::var_os("CODEX_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| env_dir("USERPROFILE", Some("HOME")).map(|h| h.join(".codex")))
}

/// Read-only adapter for Claude Desktop / Claude Code local usage caches & stats-cache.json.
#[derive(Debug, Default)]
pub struct ClaudeAdapter;

impl AiQuotaAdapter for ClaudeAdapter {
    fn provider(&self) -> AiProviderKind {
        AiProviderKind::Claude
    }

    fn fetch_quota(&self, ctx: &QuotaQueryContext<'_>) -> AiQuotaEntry {
        if let Some(override_path) = ctx.account.local_cache_override.as_deref() {
            return fetch_readonly_cache(
                ctx,
                &[override_path.to_path_buf()],
                "未找到本机 Claude Desktop / Claude Code 只读用量缓存，请先登录客户端",
                parse_claude_cache_json,
            );
        }
        let paths = claude_candidate_paths();
        let (parsed, last_err) =
            read_first_parseable_json(&paths, ctx.now_unix_secs, parse_claude_cache_json);
        if let Some(quota) = parsed {
            return entry_from_local_result(ctx, Ok(quota), "状态异常");
        }
        if let Some(dir) = claude_home_dir()
            && let Some(local_status) = probe_claude_local_dir(&dir, ctx.now_unix_secs)
        {
            return entry_from_local_result(ctx, Ok(local_status), "状态异常");
        }
        match last_err {
            Some(err) => build_error_entry(ctx, "状态异常", err),
            None => build_error_entry(
                ctx,
                "未检测到本地缓存",
                "未找到本机 Claude Desktop / Claude Code 只读用量缓存，请先登录客户端",
            ),
        }
    }
}

/// Read-only adapter for local `~/.codex` quota cache, rollout session logs, and CLI config.
#[derive(Debug, Default)]
pub struct CodexAdapter;

impl AiQuotaAdapter for CodexAdapter {
    fn provider(&self) -> AiProviderKind {
        AiProviderKind::Codex
    }

    fn fetch_quota(&self, ctx: &QuotaQueryContext<'_>) -> AiQuotaEntry {
        if let Some(override_path) = ctx.account.local_cache_override.as_deref() {
            return fetch_readonly_cache(
                ctx,
                &[override_path.to_path_buf()],
                "未检测到 ~/.codex 本地额度缓存，请先运行 codex login",
                parse_codex_cache_json,
            );
        }
        let paths = codex_candidate_paths();
        let (parsed, last_err) =
            read_first_parseable_json(&paths, ctx.now_unix_secs, parse_codex_cache_json);
        if let Some(quota) = parsed {
            return entry_from_local_result(ctx, Ok(quota), "状态异常");
        }
        if let Some(dir) = codex_home_dir()
            && let Some(local_status) = probe_codex_local_dir(&dir, ctx.now_unix_secs)
        {
            return entry_from_local_result(ctx, Ok(local_status), "状态异常");
        }
        match last_err {
            Some(err) => build_error_entry(ctx, "状态异常", err),
            None => build_error_entry(
                ctx,
                "未检测到本地缓存",
                "未检测到 ~/.codex 本地套餐额度缓存，请先运行 codex login",
            ),
        }
    }
}

/// Read-only adapter for Antigravity CLI (`agy usage --json` primary, local JSON cache fallback).
#[derive(Debug, Default)]
pub struct AntigravityAdapter;

impl AiQuotaAdapter for AntigravityAdapter {
    fn provider(&self) -> AiProviderKind {
        AiProviderKind::Antigravity
    }

    fn fetch_quota(&self, ctx: &QuotaQueryContext<'_>) -> AiQuotaEntry {
        let group_selector = agy_group_selector_for_account(ctx.account);
        if let Some(override_path) = ctx.account.local_cache_override.as_deref() {
            let paths = vec![override_path.to_path_buf()];
            return fetch_readonly_cache(
                ctx,
                &paths,
                "未检测到 Antigravity 官方 CLI 本地状态缓存，请先登录",
                |val, now| {
                    if val.get("command").is_some() || val.get("groups").is_some() {
                        parse_agy_usage_json(val, Some(group_selector), now)
                    } else {
                        parse_antigravity_cache_json(val, now)
                    }
                },
            );
        }

        let cli_error = match fetch_agy_usage_cached() {
            Ok(Some(json)) => {
                return entry_from_local_result(
                    ctx,
                    parse_agy_usage_json(&json, Some(group_selector), ctx.now_unix_secs),
                    "状态异常",
                );
            }
            Ok(None) => None,
            Err(err) => Some(err),
        };

        let paths = build_candidate_paths(
            None,
            &[
                &[".gemini", "antigravity-cli", "quota_cache.json"],
                &[".gemini", "antigravity-cli", "status.json"],
                &[".gemini", "antigravity", "usage.json"],
            ],
            &[],
            &[&["Antigravity", "quota_cache.json"]],
        );
        match read_first_existing_json(&paths) {
            Ok(Some(json)) => entry_from_local_result(
                ctx,
                parse_antigravity_cache_json(&json, ctx.now_unix_secs),
                "状态异常",
            ),
            Ok(None) => match cli_error {
                Some(err) => build_error_entry(ctx, "CLI 查询失败", err),
                None => build_error_entry(
                    ctx,
                    "未检测到本地缓存",
                    "未检测到 Antigravity 官方 CLI（agy）或本地状态缓存，请先登录",
                ),
            },
            Err(err) => build_error_entry(ctx, "缓存读取失败", err),
        }
    }
}

/// Returns `true` if a local readable & parseable quota cache or local CLI directory exists.
pub(crate) fn has_readable_local_cache(provider: AiProviderKind, now_unix_secs: i64) -> bool {
    match provider {
        AiProviderKind::Claude => {
            let paths = claude_candidate_paths();
            read_first_parseable_json(&paths, now_unix_secs, parse_claude_cache_json)
                .0
                .is_some()
                || claude_home_dir()
                    .is_some_and(|dir| probe_claude_local_dir(&dir, now_unix_secs).is_some())
        }
        AiProviderKind::Codex => {
            let paths = codex_candidate_paths();
            read_first_parseable_json(&paths, now_unix_secs, parse_codex_cache_json)
                .0
                .is_some()
                || codex_home_dir()
                    .is_some_and(|dir| probe_codex_local_dir(&dir, now_unix_secs).is_some())
        }
        AiProviderKind::Kiro => {
            let paths = build_candidate_paths(
                None,
                &[&[".kiro", "usage.json"], &[".kiro", "quota.json"]],
                &[&[
                    "Kiro",
                    "User",
                    "globalStorage",
                    "kiro.kiroagent",
                    "usage.json",
                ]],
                &[],
            );
            matches!(
                read_first_existing_json(&paths),
                Ok(Some(val)) if parse_kiro_cache_json(&val, now_unix_secs).is_ok()
            )
        }
        _ => false,
    }
}

define_local_adapter!(
    readonly "Read-only adapter for Kiro local login cache and credit breakdown.",
    KiroAdapter, AiProviderKind::Kiro,
    &[&[".kiro", "usage.json"], &[".kiro", "quota.json"]],
    &[&["Kiro", "User", "globalStorage", "kiro.kiroagent", "usage.json"]], &[],
    "未检测到 Kiro 本地登录缓存与点数明细，请先启动并登录 Kiro",
    parse_kiro_cache_json
);

define_local_adapter!(
    session "Read-only local cache / encrypted session adapter for Kimi.",
    KimiAdapter, AiProviderKind::Kimi,
    &[&[".kimi", "quota_cache.json"]], &[], &[&["Kimi", "quota_cache.json"]],
    "未检测到 Kimi 本地缓存，请登录客户端或配置加密会话接口"
);

define_local_adapter!(
    session "Read-only local cache / encrypted session adapter for WorkBuddy.",
    WorkBuddyAdapter, AiProviderKind::WorkBuddy,
    &[&[".workbuddy", "quota_cache.json"]], &[&["WorkBuddy", "quota_cache.json"]], &[],
    "未检测到 WorkBuddy 本地缓存，请先登录或配置加密会话接口"
);

define_local_adapter!(
    session "Read-only local cache / encrypted session adapter for Doubao.",
    DoubaoAdapter, AiProviderKind::Doubao,
    &[], &[&["Doubao", "quota_cache.json"]], &[&["Doubao", "quota_cache.json"]],
    "未检测到豆包本地登录缓存，请登录客户端或配置加密会话接口"
);

define_local_adapter!(
    session "Read-only local cache / encrypted session adapter for Gemini CLI & desktop state.",
    GeminiAdapter, AiProviderKind::Gemini,
    &[&[".gemini", "quota_cache.json"], &[".gemini", "usage.json"]], &[], &[],
    "未检测到 ~/.gemini 本地额度缓存，请先登录 Gemini CLI 或配置加密会话接口"
);

define_local_adapter!(
    session "Read-only local cache / encrypted session adapter for Grok Bot.",
    GrokBotAdapter, AiProviderKind::GrokBot,
    &[&[".grok", "quota_cache.json"]], &[], &[&["GrokBot", "quota_cache.json"]],
    "未检测到 Grok Bot 本地缓存，请先配置加密会话 Cookie/Token"
);
