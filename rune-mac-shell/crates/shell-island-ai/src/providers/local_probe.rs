//! Strictly read-only local quota probing for Claude Code / Claude Desktop
//! and Codex CLI (`~/.claude`, `~/.codex`).
//!
//! Only real subscription quota / rate-limit ratios and reset countdowns are extracted.
//! Historical session counts, token totals, message counts, and model names are intentionally
//! excluded so the AI Quota Monitor displays pure quota metrics only.

use std::fs::{self, File};
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde_json::Value;
use shell_island_core::AiQuotaBar;

use crate::adapter::{format_reset_countdown, parse_reset_value};
use crate::providers::local_clients::{
    ParsedLocalQuota, parse_claude_cache_json, parse_codex_cache_json,
};

const MAX_DIR_SCAN: usize = 256;
const MAX_JSONL_TAIL_BYTES: u64 = 256 * 1024;

fn json_f64(v: &Value) -> Option<f64> {
    if let Some(n) = v.as_f64() {
        return n.is_finite().then_some(n);
    }
    v.as_str()
        .and_then(|s| s.trim().trim_end_matches('%').replace(',', "").parse().ok())
        .filter(|n: &f64| n.is_finite())
}

/// Builds structured quota bars for standard 5-hour and weekly subscription windows.
pub(crate) fn build_window_bars(
    five_hour: Option<(f32, String)>,
    weekly: Option<(f32, String)>,
) -> Vec<AiQuotaBar> {
    let mut bars = Vec::new();
    if let Some((rem, reset)) = five_hour {
        let clamped = rem.clamp(0.0, 1.0);
        bars.push(AiQuotaBar {
            label: "5h".to_owned(),
            remaining_01: clamped,
            percent_text: format!("{}%", (clamped * 100.0).round() as u32),
            reset_countdown_text: reset,
            accent_rgb: None,
        });
    }
    if let Some((rem, reset)) = weekly {
        let clamped = rem.clamp(0.0, 1.0);
        bars.push(AiQuotaBar {
            label: "周额度".to_owned(),
            remaining_01: clamped,
            percent_text: format!("{}%", (clamped * 100.0).round() as u32),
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
        .filter(|s| {
            s.get("t")
                .and_then(Value::as_i64)
                .is_some_and(|t| t > 0 && t <= now_ms)
        })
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
            format!("周额度 {}%", (w * 100.0).round() as u32),
        ),
        (Some(f), None) => (
            f,
            format!("5h 剩余 {}%", (f * 100.0).round() as u32),
            String::new(),
        ),
        (None, Some(w)) => (
            w,
            format!("周额度 {}%", (w * 100.0).round() as u32),
            String::new(),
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
            format!("周额度 {}%", (w * 100.0).round() as u32),
            r.clone(),
        ),
        (Some((f, r)), None) => (
            *f,
            format!("5h 剩余 {}%", (f * 100.0).round() as u32),
            String::new(),
            r.clone(),
        ),
        (None, Some((w, r))) => (
            *w,
            format!("周额度 {}%", (w * 100.0).round() as u32),
            String::new(),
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

/// Strictly read-only local directory probe for `~/.claude`.
///
/// Only succeeds when an actual subscription quota snapshot file exists inside `claude_dir`.
/// Session/project counts and `stats-cache.json` token logs are ignored.
pub(crate) fn probe_claude_local_dir(
    claude_dir: &Path,
    now_unix_secs: i64,
) -> Option<ParsedLocalQuota> {
    if !claude_dir.is_dir() {
        return None;
    }
    for file_name in [
        "daozai-usage.json",
        "usage_cache.json",
        "statusline.json",
        "plan-usage-history.json",
    ] {
        let path = claude_dir.join(file_name);
        if !path.is_file() {
            continue;
        }
        let Ok(raw) = fs::read(&path) else {
            continue;
        };
        let stripped = raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&raw);
        let Ok(val) = serde_json::from_slice::<Value>(stripped) else {
            continue;
        };
        if let Ok(parsed) = parse_claude_cache_json(&val, now_unix_secs)
            && parsed.primary_remaining_01.is_some()
        {
            return Some(parsed);
        }
    }
    None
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

/// Strictly read-only probe of `~/.codex` (`quota.json`/`usage.json`/`rate_limits.json` and
/// recent `sessions/**/rollout-*.jsonl` files) for real `rate_limits` quota windows.
/// Returns `None` when only session counts, token totals, or model configs exist.
pub(crate) fn probe_codex_local_dir(
    codex_dir: &Path,
    now_unix_secs: i64,
) -> Option<ParsedLocalQuota> {
    if !codex_dir.is_dir() {
        return None;
    }
    for file_name in ["quota.json", "usage.json", "rate_limits.json"] {
        let path = codex_dir.join(file_name);
        if !path.is_file() {
            continue;
        }
        let Ok(raw) = fs::read(&path) else {
            continue;
        };
        let stripped = raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&raw);
        let Ok(val) = serde_json::from_slice::<Value>(stripped) else {
            continue;
        };
        if let Ok(parsed) = parse_codex_cache_json(&val, now_unix_secs)
            && parsed.primary_remaining_01.is_some()
        {
            return Some(parsed);
        }
    }

    let mut rollout_files = Vec::new();
    collect_recent_jsonl_files(&codex_dir.join("sessions"), 4, &mut rollout_files);
    rollout_files.sort_by_key(|a| std::cmp::Reverse(a.0));

    for (_, path) in rollout_files.iter().take(12) {
        let Some(tail) = read_tail_utf8(path, MAX_JSONL_TAIL_BYTES) else {
            continue;
        };
        for line in tail.lines().rev() {
            if !line.contains("rate_limits")
                && !line.contains("rateLimits")
                && !line.contains("rate_limit")
            {
                continue;
            }
            let Ok(val) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            if let Ok(parsed) = parse_codex_cache_json(&val, now_unix_secs)
                && parsed.primary_remaining_01.is_some()
            {
                return Some(parsed);
            }
        }
    }
    None
}
