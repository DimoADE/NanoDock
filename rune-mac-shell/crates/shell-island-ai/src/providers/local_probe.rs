//! Strictly read-only local stats & session probing for Claude Code / Claude Desktop
//! and Codex CLI (`~/.claude`, `~/.codex`) when remote quota snapshots are unavailable.

use std::fs::{self, File};
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde_json::Value;
use shell_island_core::AiQuotaBar;

use crate::adapter::{format_reset_countdown, format_thousands, parse_reset_value};
use crate::providers::local_clients::{ParsedLocalQuota, parse_codex_cache_json};

const MAX_DIR_SCAN: usize = 256;
const MAX_JSONL_TAIL_BYTES: u64 = 256 * 1024;
const MAX_SMALL_FILE_BYTES: usize = 64 * 1024;

pub(crate) fn format_compact_tokens(tokens: u64) -> String {
    if tokens >= 1_000_000_000 {
        format!("{:.1}B", tokens as f64 / 1_000_000_000.0)
    } else if tokens >= 1_000_000 {
        format!("{:.1}M", tokens as f64 / 1_000_000.0)
    } else if tokens >= 1_000 {
        format!("{:.1}K", tokens as f64 / 1_000.0)
    } else {
        format_thousands(tokens as i64)
    }
}

fn json_u64(v: &Value) -> Option<u64> {
    v.as_u64()
        .or_else(|| v.as_i64().and_then(|n| u64::try_from(n).ok()))
        .or_else(|| {
            v.as_f64()
                .filter(|n| n.is_finite() && *n >= 0.0)
                .map(|n| n.round() as u64)
        })
}

fn json_f64(v: &Value) -> Option<f64> {
    if let Some(n) = v.as_f64() {
        return n.is_finite().then_some(n);
    }
    v.as_str()
        .and_then(|s| s.trim().trim_end_matches('%').replace(',', "").parse().ok())
        .filter(|n: &f64| n.is_finite())
}

fn build_window_bars(
    five_hour: Option<(f32, String)>,
    weekly: Option<(f32, String)>,
) -> Vec<AiQuotaBar> {
    let mut bars = Vec::new();
    if let Some((rem, reset)) = five_hour {
        bars.push(AiQuotaBar {
            label: "5h 窗口".to_owned(),
            remaining_01: rem,
            percent_text: format!("{}%", (rem * 100.0).round() as u32),
            reset_countdown_text: reset,
            accent_rgb: None,
        });
    }
    if let Some((rem, reset)) = weekly {
        bars.push(AiQuotaBar {
            label: "7d 周期".to_owned(),
            remaining_01: rem,
            percent_text: format!("{}%", (rem * 100.0).round() as u32),
            reset_countdown_text: reset,
            accent_rgb: None,
        });
    }
    bars
}

/// Parses Claude Desktop `plan-usage-history.json` (`version: 2, samples: [{t, org, u: {fh, sd}}]`).
pub(crate) fn parse_claude_plan_usage_history(
    value: &Value,
    now_unix_secs: i64,
) -> Option<ParsedLocalQuota> {
    let samples = value.get("samples")?.as_array()?;
    let now_ms = (now_unix_secs.saturating_add(60)).saturating_mul(1000);
    let latest = samples
        .iter()
        .filter(|s| s.get("t").and_then(Value::as_i64).is_some_and(|t| t > 0 && t <= now_ms))
        .max_by_key(|s| s.get("t").and_then(Value::as_i64).unwrap_or(0))?;
    let usage = latest.get("u").unwrap_or(latest);
    let fh = usage
        .get("fh")
        .and_then(json_f64)
        .filter(|n| (0.0..=100.0).contains(n))
        .map(|u| ((100.0 - u) / 100.0).clamp(0.0, 1.0) as f32);
    let sd = usage
        .get("sd")
        .and_then(json_f64)
        .filter(|n| (0.0..=100.0).contains(n))
        .map(|u| ((100.0 - u) / 100.0).clamp(0.0, 1.0) as f32);

    let (primary_ratio, primary_text, secondary_text) = match (fh, sd) {
        (Some(f), Some(w)) => (
            f,
            format!("5h 剩余 {}%", (f * 100.0).round() as u32),
            format!("周额度 {}% · Claude 桌面记录", (w * 100.0).round() as u32),
        ),
        (Some(f), None) => (
            f,
            format!("5h 剩余 {}%", (f * 100.0).round() as u32),
            "Claude 桌面记录".to_owned(),
        ),
        (None, Some(w)) => (
            w,
            format!("周额度 {}%", (w * 100.0).round() as u32),
            "Claude 桌面记录".to_owned(),
        ),
        (None, None) => return None,
    };

    Some(ParsedLocalQuota {
        primary_remaining_01: Some(primary_ratio),
        primary_text,
        secondary_text,
        reset_countdown_text: String::new(),
        quota_bars: build_window_bars(
            fh.map(|r| (r, String::new())),
            sd.map(|r| (r, String::new())),
        ),
    })
}

/// Parses Claude API/cache `limits` array (`[{kind: "session" | "weekly_all", percent/utilization, resets_at}]`).
pub(crate) fn parse_claude_limits_array(
    value: &Value,
    now_unix_secs: i64,
) -> Option<ParsedLocalQuota> {
    let limits = value.get("limits")?.as_array()?;
    let extract = |kind_name: &str| -> Option<(f32, String)> {
        let row = limits
            .iter()
            .find(|r| r.get("kind").and_then(Value::as_str) == Some(kind_name))?;
        let used = row
            .get("utilization")
            .or_else(|| row.get("used_percentage"))
            .or_else(|| row.get("used_percent"))
            .or_else(|| row.get("percent"))
            .and_then(json_f64)
            .filter(|n| (0.0..=100.0).contains(n))?;
        let rem = ((100.0 - used) / 100.0).clamp(0.0, 1.0) as f32;
        let reset = row
            .get("resets_at")
            .or_else(|| row.get("reset_at"))
            .and_then(parse_reset_value)
            .map(|ts| format_reset_countdown(ts, now_unix_secs))
            .unwrap_or_default();
        Some((rem, reset))
    };

    let fh = extract("session");
    let sd = extract("weekly_all");
    let (primary_ratio, primary_text, secondary_text, reset) = match (&fh, &sd) {
        (Some((f, r)), Some((w, _))) => (
            *f,
            format!("5h 剩余 {}%", (f * 100.0).round() as u32),
            format!("周额度 {}% · Claude 本地缓存", (w * 100.0).round() as u32),
            r.clone(),
        ),
        (Some((f, r)), None) => (
            *f,
            format!("5h 剩余 {}%", (f * 100.0).round() as u32),
            "Claude 本地缓存".to_owned(),
            r.clone(),
        ),
        (None, Some((w, r))) => (
            *w,
            format!("周额度 {}%", (w * 100.0).round() as u32),
            "Claude 本地缓存".to_owned(),
            r.clone(),
        ),
        (None, None) => return None,
    };

    Some(ParsedLocalQuota {
        primary_remaining_01: Some(primary_ratio),
        primary_text,
        secondary_text,
        reset_countdown_text: reset,
        quota_bars: build_window_bars(fh, sd),
    })
}

/// Parses real Claude Code `~/.claude/stats-cache.json` (`dailyActivity`, `modelUsage`, `totalSessions`).
pub(crate) fn parse_claude_stats_cache_json(value: &Value) -> Option<ParsedLocalQuota> {
    let has_stats = value.get("dailyActivity").is_some()
        || value.get("modelUsage").is_some()
        || value.get("totalSessions").is_some()
        || value.get("totalMessages").is_some()
        || value.get("dailyModelTokens").is_some();
    if !has_stats {
        return None;
    }

    let mut io_tokens = 0u64;
    let mut cache_tokens = 0u64;
    let mut cost_usd = 0.0f64;
    if let Some(map) = value.get("modelUsage").and_then(Value::as_object) {
        for usage in map.values() {
            let inp = usage.get("inputTokens").and_then(json_u64).unwrap_or(0);
            let out = usage.get("outputTokens").and_then(json_u64).unwrap_or(0);
            let c_read = usage
                .get("cacheReadInputTokens")
                .and_then(json_u64)
                .unwrap_or(0);
            let c_create = usage
                .get("cacheCreationInputTokens")
                .and_then(json_u64)
                .unwrap_or(0);
            io_tokens = io_tokens.saturating_add(inp).saturating_add(out);
            cache_tokens = cache_tokens.saturating_add(c_read).saturating_add(c_create);
            if let Some(cost) = usage.get("costUSD").and_then(json_f64) {
                cost_usd += cost;
            }
        }
    }
    if io_tokens == 0
        && let Some(days) = value.get("dailyModelTokens").and_then(Value::as_array)
    {
        for day in days {
            if let Some(by_model) = day.get("tokensByModel").and_then(Value::as_object) {
                for count in by_model.values().filter_map(json_u64) {
                    io_tokens = io_tokens.saturating_add(count);
                }
            }
        }
    }

    let mut activity_sessions = 0u64;
    let mut activity_messages = 0u64;
    let mut latest_day: Option<(&str, u64)> = None;
    if let Some(days) = value.get("dailyActivity").and_then(Value::as_array) {
        for day in days {
            let s = day.get("sessionCount").and_then(json_u64).unwrap_or(0);
            let m = day.get("messageCount").and_then(json_u64).unwrap_or(0);
            activity_sessions = activity_sessions.saturating_add(s);
            activity_messages = activity_messages.saturating_add(m);
            if let Some(date) = day.get("date").and_then(Value::as_str).filter(|d| !d.is_empty())
                && latest_day.is_none_or(|(prev, _)| date >= prev)
            {
                latest_day = Some((date, m));
            }
        }
    }

    let total_sessions = value
        .get("totalSessions")
        .and_then(json_u64)
        .unwrap_or(activity_sessions);
    let total_messages = value
        .get("totalMessages")
        .and_then(json_u64)
        .unwrap_or(activity_messages);

    let effective_tokens = if io_tokens > 0 { io_tokens } else { cache_tokens };
    let primary_text = if effective_tokens > 0 {
        format!("本地累计 {} Tokens", format_compact_tokens(effective_tokens))
    } else if total_sessions > 0 || total_messages > 0 {
        format!(
            "{} 会话 · {} 消息",
            format_thousands(total_sessions as i64),
            format_thousands(total_messages as i64)
        )
    } else {
        "Claude Code 本地统计就绪".to_owned()
    };

    let mut parts = Vec::new();
    if effective_tokens > 0 && (total_sessions > 0 || total_messages > 0) {
        parts.push(format!(
            "{} 会话 · {} 消息",
            format_thousands(total_sessions as i64),
            format_thousands(total_messages as i64)
        ));
    }
    if let Some((date, msgs)) = latest_day {
        parts.push(format!("最近 {date}: {msgs} 消息"));
    }
    if cost_usd >= 0.01 {
        parts.push(format!("估算 ${cost_usd:.2}"));
    }
    let secondary_text = if parts.is_empty() {
        "Claude Code 本地统计".to_owned()
    } else {
        parts.join(" · ")
    };

    let reset_countdown_text = value
        .get("lastComputedDate")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|d| format!("统计至 {d}"))
        .unwrap_or_default();

    Some(ParsedLocalQuota {
        primary_remaining_01: None,
        primary_text,
        secondary_text,
        reset_countdown_text,
        quota_bars: Vec::new(),
    })
}

/// Parses Codex local token usage / session stats JSON when rate-limit ratios are absent.
pub(crate) fn parse_codex_local_stats_json(value: &Value) -> Option<ParsedLocalQuota> {
    let usage = value
        .get("total_token_usage")
        .or_else(|| value.get("token_usage"))
        .or_else(|| value.get("info").and_then(|i| i.get("total_token_usage")))
        .or_else(|| {
            value
                .get("payload")
                .and_then(|p| p.get("info"))
                .and_then(|i| i.get("total_token_usage"))
        });

    if let Some(u) = usage {
        let inp = u.get("input_tokens").and_then(json_u64).unwrap_or(0);
        let out = u.get("output_tokens").and_then(json_u64).unwrap_or(0);
        let total = u
            .get("total_tokens")
            .and_then(json_u64)
            .unwrap_or_else(|| inp.saturating_add(out));
        if total > 0 {
            let mut parts = Vec::new();
            if inp > 0 || out > 0 {
                parts.push(format!(
                    "输入 {} · 输出 {}",
                    format_compact_tokens(inp),
                    format_compact_tokens(out)
                ));
            }
            parts.push("Codex 本地会话".to_owned());
            return Some(ParsedLocalQuota {
                primary_remaining_01: None,
                primary_text: format!("最近会话 {} Tokens", format_compact_tokens(total)),
                secondary_text: parts.join(" · "),
                reset_countdown_text: String::new(),
                quota_bars: Vec::new(),
            });
        }
    }

    if let Some(sessions) = value
        .get("total_sessions")
        .or_else(|| value.get("sessions"))
        .and_then(json_u64)
    {
        let model = value
            .get("model")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let secondary = match model {
            Some(m) => format!("Codex · {m} · 暂无远端额度"),
            None => "Codex 本地会话统计".to_owned(),
        };
        return Some(ParsedLocalQuota {
            primary_remaining_01: None,
            primary_text: format!("本地 {} 个会话", format_thousands(sessions as i64)),
            secondary_text: secondary,
            reset_countdown_text: String::new(),
            quota_bars: Vec::new(),
        });
    }
    None
}

fn count_dir_entries_matching(dir: &Path, suffix: Option<&str>) -> usize {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .take(MAX_DIR_SCAN)
        .filter(|e| match suffix {
            Some(ext) => e
                .path()
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.eq_ignore_ascii_case(ext)),
            None => true,
        })
        .count()
}

/// Strictly read-only local directory probe for `~/.claude` when no quota/stats cache exists.
pub(crate) fn probe_claude_local_dir(claude_dir: &Path) -> Option<ParsedLocalQuota> {
    if !claude_dir.is_dir() {
        return None;
    }
    let session_count = count_dir_entries_matching(&claude_dir.join("sessions"), Some("json"))
        .max(count_dir_entries_matching(&claude_dir.join("sessions"), None));
    let project_count = count_dir_entries_matching(&claude_dir.join("projects"), None);
    let has_settings = claude_dir.join("settings.json").is_file();
    let has_parent_cfg = claude_dir
        .parent()
        .is_some_and(|p| p.join(".claude.json").is_file());

    if session_count == 0 && project_count == 0 && !has_settings && !has_parent_cfg {
        return None;
    }

    let primary_text = if session_count > 0 {
        format!("本地 {session_count} 个会话")
    } else if project_count > 0 {
        format!("本地 {project_count} 个项目")
    } else {
        "Claude 本地已就绪".to_owned()
    };
    let mut parts = Vec::new();
    if session_count > 0 && project_count > 0 {
        parts.push(format!("{project_count} 个项目"));
    }
    parts.push("暂无 5h 远端额度缓存".to_owned());

    Some(ParsedLocalQuota {
        primary_remaining_01: None,
        primary_text,
        secondary_text: parts.join(" · "),
        reset_countdown_text: String::new(),
        quota_bars: Vec::new(),
    })
}

fn collect_recent_jsonl_files(dir: &Path, depth_left: usize, out: &mut Vec<(i64, PathBuf)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten().take(MAX_DIR_SCAN) {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() && depth_left > 0 {
            collect_recent_jsonl_files(&path, depth_left - 1, out);
        } else if meta.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("jsonl"))
        {
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            out.push((mtime, path));
        }
    }
}

fn read_tail_utf8(path: &Path, max_bytes: u64) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    if len > max_bytes {
        file.seek(SeekFrom::End(-(max_bytes as i64))).ok()?;
    }
    let mut buf = Vec::with_capacity(len.min(max_bytes) as usize);
    file.take(max_bytes).read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn read_codex_config_model(codex_dir: &Path) -> Option<String> {
    let path = codex_dir.join("config.toml");
    let raw = read_tail_utf8(&path, MAX_SMALL_FILE_BYTES as u64)?;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') || trimmed.starts_with('[') {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("model")
            && let Some(after_eq) = rest.trim_start().strip_prefix('=')
        {
            let val = after_eq
                .split('#')
                .next()
                .unwrap_or("")
                .trim()
                .trim_matches('"')
                .trim_matches('\'');
            if !val.is_empty() {
                return Some(val.to_owned());
            }
        }
    }
    None
}

fn count_non_empty_lines(path: &Path) -> usize {
    read_tail_utf8(path, MAX_JSONL_TAIL_BYTES)
        .map(|raw| raw.lines().filter(|l| !l.trim().is_empty()).count())
        .unwrap_or(0)
}

/// Strictly read-only probe of `~/.codex` sessions (`rollout-*.jsonl`), `session_index.jsonl`,
/// and `config.toml` when no explicit `quota.json`/`usage.json` exists.
pub(crate) fn probe_codex_local_dir(
    codex_dir: &Path,
    now_unix_secs: i64,
) -> Option<ParsedLocalQuota> {
    if !codex_dir.is_dir() {
        return None;
    }
    let model = read_codex_config_model(codex_dir);
    let mut rollout_files = Vec::new();
    collect_recent_jsonl_files(&codex_dir.join("sessions"), 4, &mut rollout_files);
    rollout_files.sort_by_key(|a| std::cmp::Reverse(a.0));

    let mut fallback_tokens: Option<ParsedLocalQuota> = None;
    for (_, path) in rollout_files.iter().take(3) {
        let Some(tail) = read_tail_utf8(path, MAX_JSONL_TAIL_BYTES) else {
            continue;
        };
        for line in tail.lines().rev() {
            let has_rate = line.contains("rate_limits");
            let has_tokens = line.contains("total_token_usage");
            if !has_rate && !has_tokens {
                continue;
            }
            let Ok(val) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            if has_rate && let Ok(parsed) = parse_codex_cache_json(&val, now_unix_secs)
                && parsed.primary_remaining_01.is_some()
            {
                return Some(parsed);
            }
            if fallback_tokens.is_none()
                && has_tokens
                && let Some(mut stats) = parse_codex_local_stats_json(&val)
            {
                if let Some(ref m) = model {
                    stats.secondary_text = format!("{} · {m}", stats.secondary_text);
                }
                fallback_tokens = Some(stats);
            }
        }
    }
    if let Some(stats) = fallback_tokens {
        return Some(stats);
    }

    let indexed_sessions = count_non_empty_lines(&codex_dir.join("session_index.jsonl"));
    let session_count = indexed_sessions.max(rollout_files.len());
    let has_config = codex_dir.join("config.toml").is_file()
        || codex_dir.join("version.json").is_file()
        || codex_dir.join("history.jsonl").is_file();

    if session_count == 0 && !has_config {
        return None;
    }

    let primary_text = if session_count > 0 {
        format!("本地 {} 个会话", format_thousands(session_count as i64))
    } else {
        "Codex 本地已就绪".to_owned()
    };
    let secondary_text = match model {
        Some(m) => format!("Codex · {m} · 暂无远端额度缓存"),
        None => "Codex 本地配置就绪 · 暂无远端额度缓存".to_owned(),
    };

    Some(ParsedLocalQuota {
        primary_remaining_01: None,
        primary_text,
        secondary_text,
        reset_countdown_text: String::new(),
        quota_bars: Vec::new(),
    })
}
