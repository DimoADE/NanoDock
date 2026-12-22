//! API-key balance and coding-plan subscription adapters built on hardened `ureq` HTTPS calls:
//! - [`DeepSeekAdapter`] (`/user/balance` official balance + top-up/granted breakdown)
//! - [`GlmCodingPlanAdapter`]
//! - [`OpenCodeGoAdapter`]
//! - [`MiniMaxCodingPlanAdapter`]

use serde_json::Value;
use shell_island_core::{AiProviderKind, AiQuotaEntry};

use crate::adapter::{
    AiQuotaAdapter, QuotaQueryContext, build_error_entry, build_quota_entry,
    format_duration_secs, format_reset_countdown, format_thousands, http_get_json,
    parse_reset_value,
};

const DEEPSEEK_BALANCE_URL: &str = "https://api.deepseek.com/user/balance";
const GLM_CODING_PLAN_URL: &str = "https://open.bigmodel.cn/api/coding/paas/v4/quota";
const OPENCODE_GO_URL: &str = "https://api.opencode.ai/v1/billing/quota";
const MINIMAX_CODING_PLAN_URL: &str =
    "https://api.minimaxi.com/v1/api/openplatform/coding_plan/remains";

/// Normalized quota or balance fields parsed from an API billing response.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedBillingQuota {
    pub primary_remaining_01: Option<f32>,
    pub primary_text: String,
    pub secondary_text: String,
    pub reset_countdown_text: String,
}

fn value_f64(val: &Value) -> Option<f64> {
    if let Some(n) = val.as_f64() {
        return n.is_finite().then_some(n);
    }
    val.as_str()
        .and_then(|s| s.trim().replace(',', "").parse::<f64>().ok())
        .filter(|n| n.is_finite())
}

fn currency_symbol(code: &str) -> &'static str {
    match code.trim().to_ascii_uppercase().as_str() {
        "CNY" | "RMB" => "¥",
        "EUR" => "€",
        "GBP" => "£",
        _ => "$",
    }
}

/// Parses DeepSeek official `GET /user/balance` JSON payload.
pub fn parse_deepseek_balance_json(value: &Value) -> Result<ParsedBillingQuota, String> {
    let is_available = value
        .get("is_available")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let infos = value
        .get("balance_infos")
        .and_then(Value::as_array)
        .ok_or_else(|| "DeepSeek 响应缺少 balance_infos 字段".to_owned())?;
    let primary_info = infos
        .iter()
        .find(|info| {
            info.get("currency")
                .and_then(Value::as_str)
                .is_some_and(|c| c.eq_ignore_ascii_case("CNY"))
        })
        .or_else(|| infos.first())
        .ok_or_else(|| "DeepSeek balance_infos 为空".to_owned())?;

    let sym = currency_symbol(
        primary_info
            .get("currency")
            .and_then(Value::as_str)
            .unwrap_or("CNY"),
    );
    let total = primary_info
        .get("total_balance")
        .and_then(value_f64)
        .ok_or_else(|| "DeepSeek total_balance 数值无效".to_owned())?;
    let topped_up = primary_info
        .get("topped_up_balance")
        .and_then(value_f64)
        .unwrap_or(0.0);
    let granted = primary_info
        .get("granted_balance")
        .and_then(value_f64)
        .unwrap_or(0.0);

    let primary_text = if is_available {
        format!("余额 {sym}{total:.2}")
    } else {
        format!("余额不足 {sym}{total:.2}")
    };
    let secondary_text = format!("充值 {sym}{topped_up:.2} · 赠送 {sym}{granted:.2}");
    Ok(ParsedBillingQuota {
        primary_remaining_01: None,
        primary_text,
        secondary_text,
        reset_countdown_text: String::new(),
    })
}

/// Parses GLM Coding Plan and OpenCode Go quota JSON payloads with reset countdown formatting.
pub fn parse_coding_plan_json(
    provider: AiProviderKind,
    value: &Value,
    now_unix_secs: i64,
) -> Result<ParsedBillingQuota, String> {
    let data = value.get("data").unwrap_or(value);
    let total = data
        .get("total")
        .or_else(|| data.get("limit"))
        .or_else(|| data.get("prompts_limit"))
        .or_else(|| data.get("tokens_limit"))
        .and_then(value_f64);
    let remaining_opt = data
        .get("remaining")
        .or_else(|| data.get("prompts_remaining"))
        .or_else(|| data.get("tokens_remaining"))
        .and_then(value_f64);
    let used_opt = data
        .get("used")
        .or_else(|| data.get("prompts_used"))
        .or_else(|| data.get("tokens_used"))
        .and_then(value_f64);

    let ratio = if let Some(pct) = data
        .get("remaining_pct")
        .or_else(|| data.get("remaining_ratio"))
        .and_then(value_f64)
    {
        let norm = if pct > 1.0 { pct / 100.0 } else { pct };
        Some(norm.clamp(0.0, 1.0) as f32)
    } else if let (Some(rem), Some(tot)) = (remaining_opt, total)
        && tot > 0.0
    {
        Some((rem / tot).clamp(0.0, 1.0) as f32)
    } else if let (Some(used), Some(tot)) = (used_opt, total)
        && tot > 0.0
    {
        Some(((tot - used) / tot).clamp(0.0, 1.0) as f32)
    } else {
        None
    };

    let unit = data
        .get("unit")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("次");
    let window = data
        .get("window_label")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let primary_text = match (ratio, remaining_opt) {
        (Some(r), _) => {
            let pct = (r * 100.0).round() as u32;
            match window {
                Some(w) => format!("{w} 剩余 {pct}%"),
                None => format!("套餐剩余 {pct}%"),
            }
        }
        (None, Some(rem)) => format!("剩余 {} {unit}", format_thousands(rem.round() as i64)),
        (None, None) => {
            return Err(format!(
                "{} 接口缺少可识别的套餐额度字段",
                provider.display_name()
            ));
        }
    };

    let plan_name = data
        .get("plan_name")
        .or_else(|| data.get("plan"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(provider.display_name());
    let secondary_text = match (remaining_opt, used_opt, total) {
        (Some(rem), _, Some(tot)) => format!(
            "{} / {} {unit} · {plan_name}",
            format_thousands(rem.round() as i64),
            format_thousands(tot.round() as i64)
        ),
        (None, Some(used), Some(tot)) => {
            let rem = (tot - used).max(0.0);
            format!(
                "{} / {} {unit} · {plan_name}",
                format_thousands(rem.round() as i64),
                format_thousands(tot.round() as i64)
            )
        }
        _ => plan_name.to_owned(),
    };

    let reset_text = extract_reset_countdown(data, now_unix_secs);
    Ok(ParsedBillingQuota {
        primary_remaining_01: ratio,
        primary_text,
        secondary_text,
        reset_countdown_text: reset_text,
    })
}

/// Parses MiniMax Coding Plan `coding_plan/remains` response (supports `model_remains[]` or flat fields).
pub fn parse_minimax_coding_plan_json(
    value: &Value,
    now_unix_secs: i64,
) -> Result<ParsedBillingQuota, String> {
    if let Some(status_code) = value
        .get("base_resp")
        .and_then(|b| b.get("status_code"))
        .and_then(Value::as_i64)
        && status_code != 0
    {
        let msg = value
            .get("base_resp")
            .and_then(|b| b.get("status_msg"))
            .and_then(Value::as_str)
            .unwrap_or("MiniMax 接口返回错误");
        return Err(format!("MiniMax 查询失败 ({status_code}): {msg}"));
    }

    if let Some(remains) = value.get("model_remains").and_then(Value::as_array)
        && let Some(first) = remains.first()
    {
        let total = first
            .get("current_interval_total_count")
            .and_then(value_f64)
            .filter(|&t| t > 0.0)
            .ok_or_else(|| "MiniMax model_remains 缺少总额度字段".to_owned())?;
        let remaining = first
            .get("current_interval_usage_count")
            .and_then(value_f64)
            .map(|rem_or_used| {
                // MiniMax `current_interval_usage_count` reports remaining count in current window
                // when `current_interval_remaining_count` is absent.
                first
                    .get("current_interval_remaining_count")
                    .and_then(value_f64)
                    .unwrap_or(rem_or_used)
            })
            .unwrap_or(0.0)
            .clamp(0.0, total);
        let ratio = (remaining / total).clamp(0.0, 1.0) as f32;
        let pct = (ratio * 100.0).round() as u32;
        let model = first
            .get("model_name")
            .and_then(Value::as_str)
            .unwrap_or("MiniMax Coding");
        let reset_text = if let Some(remains_ms) = first.get("remains_time").and_then(value_f64) {
            let secs = if remains_ms > 86_400.0 * 30.0 {
                (remains_ms / 1000.0).round() as i64
            } else {
                remains_ms.round() as i64
            };
            format_duration_secs(secs)
        } else {
            extract_reset_countdown(first, now_unix_secs)
        };
        return Ok(ParsedBillingQuota {
            primary_remaining_01: Some(ratio),
            primary_text: format!("5h 剩余 {pct}%"),
            secondary_text: format!(
                "{} / {} · {model}",
                format_thousands(remaining.round() as i64),
                format_thousands(total.round() as i64)
            ),
            reset_countdown_text: reset_text,
        });
    }

    parse_coding_plan_json(AiProviderKind::MiniMaxCodingPlan, value, now_unix_secs)
}

fn extract_reset_countdown(data: &Value, now_unix_secs: i64) -> String {
    for key in ["reset_at", "resets_at", "next_reset_time", "next_reset_at"] {
        if let Some(ts) = data.get(key).and_then(parse_reset_value) {
            return format_reset_countdown(ts, now_unix_secs);
        }
    }
    if let Some(secs) = data
        .get("reset_in_secs")
        .or_else(|| data.get("remains_seconds"))
        .and_then(value_f64)
    {
        return format_duration_secs(secs.round() as i64);
    }
    String::new()
}

fn fetch_bearer_billing<F>(
    ctx: &QuotaQueryContext<'_>,
    default_url: &str,
    parser: F,
) -> AiQuotaEntry
where
    F: Fn(&Value, i64) -> Result<ParsedBillingQuota, String>,
{
    let secret = match ctx.credentials.load_secret(&ctx.account.account_id) {
        Ok(Some(sec)) => sec,
        Ok(None) => {
            return build_error_entry(
                ctx,
                "未配置 API Key",
                format!(
                    "请在安全凭据中配置 {} API Key",
                    ctx.account.provider.display_name()
                ),
            );
        }
        Err(err) => return build_error_entry(ctx, "凭据读取失败", err),
    };

    let Some(api_key) = secret.bearer_or_key() else {
        return build_error_entry(
            ctx,
            "缺少 API Key",
            format!(
                "{} 凭据中未找到有效 API Key",
                ctx.account.provider.display_name()
            ),
        );
    };

    let endpoint = ctx
        .account
        .custom_endpoint
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(default_url);

    let auth_header = format!("Bearer {api_key}");
    let mut headers: Vec<(&str, &str)> = vec![("Authorization", auth_header.as_str())];
    for (k, v) in &secret.extra_headers {
        if !k.trim().is_empty() {
            headers.push((k.trim(), v.trim()));
        }
    }

    let (status, json) = match http_get_json(endpoint, &headers, false) {
        Ok(resp) => resp,
        Err(err) => return build_error_entry(ctx, "请求失败", err),
    };
    if status == 401 || status == 403 {
        return build_error_entry(
            ctx,
            "API Key 无效",
            format!(
                "{} 返回 HTTP {status}，请检查 API Key 是否过期或权限不足",
                ctx.account.provider.display_name()
            ),
        );
    }
    if status >= 400 {
        return build_error_entry(
            ctx,
            "接口异常",
            format!(
                "{} 接口返回 HTTP {status}",
                ctx.account.provider.display_name()
            ),
        );
    }

    match parser(&json, ctx.now_unix_secs) {
        Ok(parsed) => build_quota_entry(
            ctx,
            parsed.primary_remaining_01,
            parsed.primary_text,
            parsed.secondary_text,
            parsed.reset_countdown_text,
        ),
        Err(err) => build_error_entry(ctx, "解析失败", err),
    }
}

/// Official DeepSeek `/user/balance` API-key adapter.
#[derive(Debug, Default)]
pub struct DeepSeekAdapter;

impl AiQuotaAdapter for DeepSeekAdapter {
    fn provider(&self) -> AiProviderKind {
        AiProviderKind::DeepSeek
    }

    fn fetch_quota(&self, ctx: &QuotaQueryContext<'_>) -> AiQuotaEntry {
        fetch_bearer_billing(ctx, DEEPSEEK_BALANCE_URL, |json, _| {
            parse_deepseek_balance_json(json)
        })
    }
}

/// GLM Coding Plan subscription quota adapter.
#[derive(Debug, Default)]
pub struct GlmCodingPlanAdapter;

impl AiQuotaAdapter for GlmCodingPlanAdapter {
    fn provider(&self) -> AiProviderKind {
        AiProviderKind::GlmCodingPlan
    }

    fn fetch_quota(&self, ctx: &QuotaQueryContext<'_>) -> AiQuotaEntry {
        fetch_bearer_billing(ctx, GLM_CODING_PLAN_URL, |json, now| {
            parse_coding_plan_json(AiProviderKind::GlmCodingPlan, json, now)
        })
    }
}

/// OpenCode Go subscription quota adapter.
#[derive(Debug, Default)]
pub struct OpenCodeGoAdapter;

impl AiQuotaAdapter for OpenCodeGoAdapter {
    fn provider(&self) -> AiProviderKind {
        AiProviderKind::OpenCodeGo
    }

    fn fetch_quota(&self, ctx: &QuotaQueryContext<'_>) -> AiQuotaEntry {
        fetch_bearer_billing(ctx, OPENCODE_GO_URL, |json, now| {
            parse_coding_plan_json(AiProviderKind::OpenCodeGo, json, now)
        })
    }
}

/// MiniMax Coding Plan subscription quota adapter.
#[derive(Debug, Default)]
pub struct MiniMaxCodingPlanAdapter;

impl AiQuotaAdapter for MiniMaxCodingPlanAdapter {
    fn provider(&self) -> AiProviderKind {
        AiProviderKind::MiniMaxCodingPlan
    }

    fn fetch_quota(&self, ctx: &QuotaQueryContext<'_>) -> AiQuotaEntry {
        fetch_bearer_billing(ctx, MINIMAX_CODING_PLAN_URL, parse_minimax_coding_plan_json)
    }
}
