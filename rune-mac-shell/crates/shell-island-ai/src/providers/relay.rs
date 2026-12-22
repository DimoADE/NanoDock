//! Universal relay quota adapter supporting One API, New API, Sub2API, and declarative
//! JSON Path extraction (`AiRelayScriptConfig`), protected by strict SSRF URL validation.

use std::net::{IpAddr, ToSocketAddrs};

use serde_json::Value;
use shell_island_core::{AiProviderKind, AiQuotaEntry, AiRelayScriptConfig};
use ureq::http::Uri;

use crate::adapter::{
    AiQuotaAdapter, QuotaQueryContext, build_error_entry, build_quota_entry,
    format_reset_countdown, http_get_json, parse_reset_value,
};

const ONE_API_QUOTA_PER_UNIT: f64 = 500_000.0;

/// SSRF validation policy controlling whether loopback (`localhost` / `127.0.0.1` / `[::1]`) is permitted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RelayUrlPolicy {
    pub allow_localhost: bool,
}

/// Detected API billing dialect for a relay response.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayDialect {
    CustomPath,
    OneApi,
    NewApi,
    Sub2Api,
}

/// Normalized quota fields parsed from a relay response.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedRelayQuota {
    pub primary_remaining_01: Option<f32>,
    pub primary_text: String,
    pub secondary_text: String,
    pub reset_countdown_text: String,
}

/// Returns `true` when `host` is an explicit loopback hostname/IP (`localhost`, `127.0.0.1`, `::1`).
pub fn is_explicit_localhost_host(host: &str) -> bool {
    let normalized = normalize_host(host);
    matches!(normalized.as_str(), "localhost" | "127.0.0.1" | "::1")
}

/// Returns `true` when `ip` is blocked under SSRF protection rules.
///
/// Non-loopback private, link-local, CGNAT, ULA, broadcast, unspecified, multicast, and
/// IPv4-mapped IPv6 addresses are ALWAYS blocked, even when `allow_loopback` is `true`.
pub fn is_blocked_ip(ip: IpAddr, allow_loopback: bool) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            if v4.is_loopback() {
                return !(allow_loopback && v4.octets() == [127, 0, 0, 1]);
            }
            v4.is_private()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_unspecified()
                || v4.is_multicast()
                || (v4.octets()[0] == 100 && (v4.octets()[1] & 0b1100_0000) == 64)
        }
        IpAddr::V6(v6) => {
            if let Some(mapped_v4) = v6.to_ipv4_mapped() {
                // Reject IPv4-mapped IPv6 loopback/private bypass forms such as `[::ffff:127.0.0.1]`.
                return is_blocked_ip(IpAddr::V4(mapped_v4), false);
            }
            if v6.is_loopback() {
                return !allow_loopback;
            }
            v6.is_unspecified()
                || v6.is_multicast()
                || ((v6.segments()[0] & 0xfe00) == 0xfc00)
                || ((v6.segments()[0] & 0xffc0) == 0xfe80)
        }
    }
}

fn normalize_host(raw: &str) -> String {
    raw.trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase()
}

/// Strictly validates a relay or API URL against SSRF, private-network, and scheme rules.
///
/// - Public endpoints MUST use `https://`.
/// - Loopback endpoints (`localhost`, `127.0.0.1`, `[::1]`) are rejected unless
///   `policy.allow_localhost == true` (in which case `http://` and `https://` are both allowed).
/// - All private LAN / metadata / link-local / CGNAT / ULA / `.local` / `.internal` targets
///   are unconditionally rejected.
pub fn validate_relay_url(raw_url: &str, policy: RelayUrlPolicy) -> Result<String, String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return Err("未配置接口地址".to_owned());
    }
    let uri: Uri = trimmed
        .parse()
        .map_err(|_| "无效的 URL 格式".to_owned())?;
    let scheme = uri
        .scheme_str()
        .ok_or_else(|| "URL 缺少协议头 (https://)".to_owned())?
        .to_ascii_lowercase();
    if scheme != "https" && scheme != "http" {
        return Err(format!("不支持的协议 `{scheme}`，仅允许 HTTPS/HTTP"));
    }
    let raw_host = uri.host().ok_or_else(|| "URL 缺少主机名".to_owned())?;
    let host = normalize_host(raw_host);
    if host.is_empty() {
        return Err("URL 主机名为空".to_owned());
    }

    if is_explicit_localhost_host(&host) {
        if !policy.allow_localhost {
            return Err(
                "安全策略已拦截本机地址 (localhost/127.0.0.1/::1)，需显式勾选 allow_localhost"
                    .to_owned(),
            );
        }
        return Ok(trimmed.to_owned());
    }

    if host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".internal")
        || host.ends_with(".lan")
    {
        return Err(format!("SSRF 防护已拦截内网域名 `{host}`"));
    }

    if let Ok(ip) = host.parse::<IpAddr>() {
        if is_blocked_ip(ip, false) {
            return Err(format!("SSRF 防护已拦截私网或保留地址 `{ip}`"));
        }
    } else {
        let port = uri
            .port_u16()
            .unwrap_or(if scheme == "https" { 443 } else { 80 });
        if let Ok(addrs) = (host.as_str(), port).to_socket_addrs() {
            for addr in addrs {
                if is_blocked_ip(addr.ip(), false) {
                    return Err(format!(
                        "SSRF 防护已拦截解析到私网地址的域名 `{host}` ({})",
                        addr.ip()
                    ));
                }
            }
        }
    }

    if scheme != "https" {
        return Err("公网接口必须使用 HTTPS，避免凭据明文传输".to_owned());
    }
    Ok(trimmed.to_owned())
}

/// Evaluates a declarative JSON Path (e.g. `data.remaining`, `$.data.items[0].quota`, `data.0.used`).
pub fn extract_json_path<'a>(root: &'a Value, path: &str) -> Option<&'a Value> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let stripped = trimmed
        .strip_prefix("$.")
        .or_else(|| trimmed.strip_prefix('$'))
        .unwrap_or(trimmed);
    if stripped.is_empty() {
        return Some(root);
    }

    let mut current = root;
    for raw_seg in stripped.split('.') {
        let seg = raw_seg.trim();
        if seg.is_empty() {
            continue;
        }
        current = step_segment(current, seg)?;
    }
    Some(current)
}

fn step_segment<'a>(mut current: &'a Value, seg: &str) -> Option<&'a Value> {
    if !seg.contains('[') {
        if let Some(obj) = current.as_object() {
            return obj.get(seg);
        }
        if let Some(arr) = current.as_array()
            && let Ok(idx) = seg.parse::<usize>()
        {
            return arr.get(idx);
        }
        return None;
    }

    let mut rest = seg;
    if let Some(bracket_pos) = rest.find('[') {
        let key = &rest[..bracket_pos];
        if !key.is_empty() {
            current = current.as_object()?.get(key)?;
        }
        rest = &rest[bracket_pos..];
    }

    while let Some(after_open) = rest.strip_prefix('[') {
        let close = after_open.find(']')?;
        let idx_str = after_open[..close].trim();
        let idx = idx_str.parse::<usize>().ok()?;
        current = current.as_array()?.get(idx)?;
        rest = &after_open[close + 1..];
    }
    rest.is_empty().then_some(current)
}

/// Extracts a numeric `f64` from `root` at declarative JSON `path` (supports numeric strings).
pub fn extract_json_f64(root: &Value, path: &str) -> Option<f64> {
    let val = extract_json_path(root, path)?;
    value_to_f64(val)
}

fn value_to_f64(val: &Value) -> Option<f64> {
    if let Some(n) = val.as_f64() {
        return n.is_finite().then_some(n);
    }
    val.as_str()
        .and_then(|s| s.trim().replace(',', "").parse::<f64>().ok())
        .filter(|n| n.is_finite())
}

/// Auto-detects whether a relay response uses custom JSON Path rules, New API, One API, or Sub2API.
pub fn detect_relay_dialect(value: &Value, config: &AiRelayScriptConfig) -> RelayDialect {
    if !config.json_remaining_path.trim().is_empty() || !config.json_used_path.trim().is_empty() {
        return RelayDialect::CustomPath;
    }
    if value.get("subscription").is_some()
        || extract_json_path(value, "data.sub_remaining").is_some()
        || extract_json_path(value, "data.sub_limit").is_some()
        || value.get("used_balance").is_some()
    {
        return RelayDialect::Sub2Api;
    }
    if let Some(data) = value.get("data") {
        let has_new_api_marker = data.get("aff_quota").is_some()
            || data.get("bonus_quota").is_some()
            || data.get("request_count").is_some()
            || value.get("new_api_version").is_some();
        if has_new_api_marker && (data.get("quota").is_some() || data.get("used_quota").is_some()) {
            return RelayDialect::NewApi;
        }
        if data.get("quota").is_some() || data.get("used_quota").is_some() {
            return RelayDialect::OneApi;
        }
    }
    if value.get("hard_limit_usd").is_some() || value.get("total_usage").is_some() {
        return RelayDialect::OneApi;
    }
    RelayDialect::Sub2Api
}

/// Parses a relay JSON payload according to custom JSON Path rules or auto-detected dialect.
pub fn parse_relay_response(
    value: &Value,
    config: &AiRelayScriptConfig,
    now_unix_secs: i64,
) -> Result<(RelayDialect, ParsedRelayQuota), String> {
    let symbol = if config.currency_symbol.trim().is_empty() {
        "$"
    } else {
        config.currency_symbol.trim()
    };
    let dialect = detect_relay_dialect(value, config);
    let parsed = match dialect {
        RelayDialect::CustomPath => parse_custom_path(value, config, symbol, now_unix_secs)?,
        RelayDialect::OneApi | RelayDialect::NewApi => {
            parse_one_or_new_api(value, dialect, symbol, now_unix_secs)?
        }
        RelayDialect::Sub2Api => parse_sub2api(value, symbol, now_unix_secs)?,
    };
    Ok((dialect, parsed))
}

fn parse_custom_path(
    value: &Value,
    config: &AiRelayScriptConfig,
    symbol: &str,
    now_unix_secs: i64,
) -> Result<ParsedRelayQuota, String> {
    let remaining = (!config.json_remaining_path.trim().is_empty())
        .then(|| extract_json_f64(value, &config.json_remaining_path))
        .flatten();
    let used = (!config.json_used_path.trim().is_empty())
        .then(|| extract_json_f64(value, &config.json_used_path))
        .flatten();

    let (ratio, primary_text, secondary_text) = match (remaining, used) {
        (Some(rem), Some(u)) => {
            let ratio = (rem + u > 0.0).then_some((rem / (rem + u)).clamp(0.0, 1.0) as f32);
            (
                ratio,
                format!("剩余 {symbol}{rem:.2}"),
                format!("已用 {symbol}{u:.2} · 自定义规则"),
            )
        }
        (Some(rem), None) => (
            None,
            format!("剩余 {symbol}{rem:.2}"),
            "自定义 JSON Path".to_owned(),
        ),
        (None, Some(u)) => (
            None,
            format!("已用 {symbol}{u:.2}"),
            "自定义 JSON Path (仅已用)".to_owned(),
        ),
        (None, None) => return Err("自定义 JSON Path 未匹配到有效数值".to_owned()),
    };
    let reset_text = find_reset_countdown(value, now_unix_secs);
    Ok(ParsedRelayQuota {
        primary_remaining_01: ratio,
        primary_text,
        secondary_text,
        reset_countdown_text: reset_text,
    })
}

fn parse_one_or_new_api(
    value: &Value,
    dialect: RelayDialect,
    symbol: &str,
    now_unix_secs: i64,
) -> Result<ParsedRelayQuota, String> {
    let tag = if dialect == RelayDialect::NewApi {
        "New API"
    } else {
        "One API"
    };

    if let Some(success) = value.get("success").and_then(Value::as_bool)
        && !success
    {
        let msg = value
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("中转站接口返回失败");
        return Err(format!("{tag} 查询失败: {msg}"));
    }

    if let Some(data) = value.get("data")
        && (data.get("quota").is_some() || data.get("used_quota").is_some())
    {
        let unit = extract_json_f64(value, "data.quota_per_unit")
            .filter(|&u| u > 0.0)
            .unwrap_or(ONE_API_QUOTA_PER_UNIT);
        let rem_raw = data.get("quota").and_then(value_to_f64).unwrap_or(0.0);
        let used_raw = data.get("used_quota").and_then(value_to_f64).unwrap_or(0.0);
        let rem = rem_raw / unit;
        let used = used_raw / unit;
        let total = rem + used;
        let ratio = (total > 0.0).then_some((rem / total).clamp(0.0, 1.0) as f32);
        let bonus = data
            .get("bonus_quota")
            .and_then(value_to_f64)
            .map(|b| b / unit);
        let secondary = match bonus {
            Some(b) if b > 0.0 => format!("已用 {symbol}{used:.2} · 赠送 {symbol}{b:.2} · {tag}"),
            _ => format!("已用 {symbol}{used:.2} · {tag}"),
        };
        return Ok(ParsedRelayQuota {
            primary_remaining_01: ratio,
            primary_text: format!("余额 {symbol}{rem:.2}"),
            secondary_text: secondary,
            reset_countdown_text: find_reset_countdown(data, now_unix_secs),
        });
    }

    if let Some(hard_limit) = value.get("hard_limit_usd").and_then(value_to_f64) {
        let used = value
            .get("total_usage")
            .and_then(value_to_f64)
            .map(|u| if u > hard_limit * 10.0 { u / 100.0 } else { u })
            .unwrap_or(0.0);
        let rem = (hard_limit - used).max(0.0);
        let ratio = (hard_limit > 0.0).then_some((rem / hard_limit).clamp(0.0, 1.0) as f32);
        return Ok(ParsedRelayQuota {
            primary_remaining_01: ratio,
            primary_text: format!("余额 {symbol}{rem:.2}"),
            secondary_text: format!("已用 {symbol}{used:.2} / {symbol}{hard_limit:.2} · {tag}"),
            reset_countdown_text: find_reset_countdown(value, now_unix_secs),
        });
    }

    Err(format!("未能识别 {tag} 额度字段"))
}

fn parse_sub2api(
    value: &Value,
    symbol: &str,
    now_unix_secs: i64,
) -> Result<ParsedRelayQuota, String> {
    let sub = value
        .get("subscription")
        .or_else(|| value.get("data"))
        .unwrap_or(value);
    let rem = sub
        .get("remaining")
        .or_else(|| sub.get("sub_remaining"))
        .or_else(|| sub.get("balance"))
        .and_then(value_to_f64);
    let used = sub
        .get("used")
        .or_else(|| sub.get("used_balance"))
        .and_then(value_to_f64);
    let inferred_total = match (rem, used) {
        (Some(r), Some(u)) => Some(r + u),
        _ => None,
    };
    let total = sub
        .get("total")
        .or_else(|| sub.get("sub_limit"))
        .or_else(|| sub.get("limit"))
        .and_then(value_to_f64)
        .or(inferred_total);

    let inferred_rem = match (total, used) {
        (Some(t), Some(u)) => Some((t - u).max(0.0)),
        _ => None,
    };
    let remaining = rem
        .or(inferred_rem)
        .ok_or_else(|| "未能识别 Sub2API 订阅额度字段".to_owned())?;

    let ratio = total
        .filter(|&t| t > 0.0)
        .map(|t| (remaining / t).clamp(0.0, 1.0) as f32);
    let secondary = match (used, total) {
        (Some(u), Some(t)) => format!("已用 {symbol}{u:.2} / {symbol}{t:.2} · Sub2API"),
        (Some(u), None) => format!("已用 {symbol}{u:.2} · Sub2API"),
        (None, Some(t)) => format!("总额度 {symbol}{t:.2} · Sub2API"),
        (None, None) => "Sub2API".to_owned(),
    };
    Ok(ParsedRelayQuota {
        primary_remaining_01: ratio,
        primary_text: format!("剩余 {symbol}{remaining:.2}"),
        secondary_text: secondary,
        reset_countdown_text: find_reset_countdown(sub, now_unix_secs),
    })
}

fn find_reset_countdown(value: &Value, now_unix_secs: i64) -> String {
    for key in ["reset_at", "resets_at", "next_reset_at", "expired_time"] {
        if let Some(ts) = value.get(key).and_then(parse_reset_value) {
            return format_reset_countdown(ts, now_unix_secs);
        }
    }
    String::new()
}

fn resolve_relay_endpoint(config: &AiRelayScriptConfig) -> String {
    let trimmed = config.endpoint_url.trim();
    let has_custom_path =
        !config.json_remaining_path.trim().is_empty() || !config.json_used_path.trim().is_empty();
    if !has_custom_path
        && let Ok(uri) = trimmed.parse::<Uri>()
        && matches!(uri.path(), "" | "/")
    {
        return format!("{}/api/user/self", trimmed.trim_end_matches('/'));
    }
    trimmed.to_owned()
}

/// Decoupled adapter for One API / New API / Sub2API / custom JSON Path relays.
#[derive(Debug, Default)]
pub struct RelayCustomAdapter;

impl AiQuotaAdapter for RelayCustomAdapter {
    fn provider(&self) -> AiProviderKind {
        AiProviderKind::RelayCustom
    }

    fn fetch_quota(&self, ctx: &QuotaQueryContext<'_>) -> AiQuotaEntry {
        let Some(relay_cfg) = ctx.account.relay.as_ref() else {
            return build_error_entry(ctx, "未配置中转站", "请在账号设置中填写中转站查询地址");
        };
        let endpoint = resolve_relay_endpoint(relay_cfg);
        if let Err(err) = validate_relay_url(
            &endpoint,
            RelayUrlPolicy {
                allow_localhost: relay_cfg.allow_localhost,
            },
        ) {
            return build_error_entry(ctx, "地址被拦截", err);
        }

        let secret = match ctx.credentials.load_secret(&ctx.account.account_id) {
            Ok(s) => s,
            Err(err) => return build_error_entry(ctx, "凭据读取失败", err),
        };

        let mut owned_headers: Vec<(String, String)> = Vec::new();
        if let Some(sec) = secret.as_ref() {
            if let Some(token) = sec.bearer_or_key() {
                owned_headers.push(("Authorization".to_owned(), format!("Bearer {token}")));
            }
            if let Some(cookie) = sec.cookie_value() {
                owned_headers.push(("Cookie".to_owned(), cookie.to_owned()));
            }
            for (k, v) in &sec.extra_headers {
                if !k.trim().is_empty() {
                    owned_headers.push((k.trim().to_owned(), v.trim().to_owned()));
                }
            }
        }
        let header_refs: Vec<(&str, &str)> = owned_headers
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();

        let (status, json) = match http_get_json(&endpoint, &header_refs, relay_cfg.allow_localhost)
        {
            Ok(resp) => resp,
            Err(err) => return build_error_entry(ctx, "请求失败", err),
        };
        if status == 401 || status == 403 {
            return build_error_entry(
                ctx,
                "鉴权失效",
                format!("中转站返回 HTTP {status}，请检查 API Key 或令牌权限"),
            );
        }
        if status >= 400 {
            return build_error_entry(ctx, "接口异常", format!("中转站返回 HTTP {status}"));
        }

        match parse_relay_response(&json, relay_cfg, ctx.now_unix_secs) {
            Ok((_, parsed)) => build_quota_entry(
                ctx,
                parsed.primary_remaining_01,
                parsed.primary_text,
                parsed.secondary_text,
                parsed.reset_countdown_text,
            ),
            Err(err) => build_error_entry(ctx, "解析失败", err),
        }
    }
}
