//! Read-only Antigravity CLI (`agy usage --json`) quota adapter with in-memory caching.
//!
//! Locates `agy.exe` locally, runs `agy usage --json` with `CREATE_NO_WINDOW` and a strict timeout,
//! caches the parsed JSON payload for 15 seconds so multi-group refreshes (`Gemini Models` and
//! `Claude and GPT models`) spawn `agy.exe` only once, and falls back gracefully if unavailable.

use std::io::Read as _;
use std::os::windows::process::CommandExt as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::Value;
use shell_island_core::{AiProviderKind, AiQuotaBar};

use crate::adapter::{AiAccountConfig, format_reset_countdown, parse_reset_value};
use crate::providers::local_clients::ParsedLocalQuota;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const AGY_CMD_TIMEOUT: Duration = Duration::from_secs(8);
const AGY_POLL_STEP: Duration = Duration::from_millis(25);
const AGY_CACHE_TTL: Duration = Duration::from_secs(15);
const MAX_AGY_STDOUT_BYTES: u64 = 256 * 1024;

struct CachedAgyUsage {
    fetched_at: Instant,
    payload: Value,
}

static AGY_USAGE_CACHE: OnceLock<Mutex<Option<CachedAgyUsage>>> = OnceLock::new();

fn env_dir(primary: &str, fallback: Option<&str>) -> Option<PathBuf> {
    std::env::var_os(primary)
        .or_else(|| fallback.and_then(std::env::var_os))
        .map(PathBuf::from)
}

/// Returns `%USERPROFILE%\.gemini\antigravity-cli` if that directory exists locally.
pub fn antigravity_cli_state_dir() -> Option<PathBuf> {
    let dir = env_dir("USERPROFILE", Some("HOME"))?
        .join(".gemini")
        .join("antigravity-cli");
    dir.is_dir().then_some(dir)
}

/// Locates `agy.exe` via `%LOCALAPPDATA%\agy\bin\agy.exe`,
/// `%USERPROFILE%\.gemini\antigravity-cli\bin\agy.exe`, or `PATH`.
pub fn find_agy_executable() -> Option<PathBuf> {
    if let Some(local) = env_dir("LOCALAPPDATA", None) {
        let candidate = local.join("agy").join("bin").join("agy.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    if let Some(home) = env_dir("USERPROFILE", Some("HOME")) {
        let candidate = home
            .join(".gemini")
            .join("antigravity-cli")
            .join("bin")
            .join("agy.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("agy.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Determines the group selector (`"group:all"`, `"group:3p"`, or `"group:gemini"`) for an
/// Antigravity account. Unified accounts return `"group:all"` to render all 4 quota bars together.
pub fn agy_group_selector_for_account(account: &AiAccountConfig) -> &'static str {
    let id_lower = account.account_id.trim().to_ascii_lowercase();
    if id_lower.ends_with(":3p") {
        return "group:3p";
    }
    if id_lower.ends_with(":gemini") {
        return "group:gemini";
    }
    if let Some(custom) = account.custom_endpoint.as_deref() {
        let lower = custom.trim().to_ascii_lowercase();
        if lower == "group:3p"
            || lower == "3p"
            || lower.contains("claude")
            || lower.contains("gpt")
        {
            return "group:3p";
        }
        if lower == "group:gemini" || lower == "gemini" {
            return "group:gemini";
        }
    }
    "group:all"
}

fn wants_unified_all_groups(group_selector: Option<&str>) -> bool {
    match group_selector.map(|s| s.trim().to_ascii_lowercase()) {
        None => true,
        Some(ref s) if s.is_empty() || s == "group:all" || s == "all" => true,
        _ => false,
    }
}

fn build_group_window_bars(
    group: &Value,
    prefix: &str,
    accent: [u8; 3],
    now_unix_secs: i64,
    out: &mut Vec<AiQuotaBar>,
) -> Option<f32> {
    let buckets = group.get("buckets").and_then(Value::as_array)?;
    let five_hour = buckets.iter().find(|b| is_bucket_window(b, "5h", "-5h"));
    let weekly = buckets
        .iter()
        .find(|b| is_bucket_window(b, "weekly", "-weekly"));
    let mut five_h_ratio = None;
    if let Some(b5) = five_hour
        && let Some(r5) = bucket_remaining_ratio(b5)
    {
        five_h_ratio = Some(r5);
        out.push(AiQuotaBar {
            label: format!("{prefix} 5h"),
            remaining_01: r5,
            percent_text: format!("{}%", (r5 * 100.0).round() as u32),
            reset_countdown_text: bucket_reset_text(b5, now_unix_secs),
            accent_rgb: Some(accent),
        });
    }
    if let Some(bw) = weekly
        && let Some(rw) = bucket_remaining_ratio(bw)
    {
        out.push(AiQuotaBar {
            label: format!("{prefix} 1 week"),
            remaining_01: rw,
            percent_text: format!("{}%", (rw * 100.0).round() as u32),
            reset_countdown_text: bucket_reset_text(bw, now_unix_secs),
            accent_rgb: Some(accent),
        });
    }
    five_h_ratio
}

fn wants_third_party_group(group_selector: Option<&str>) -> bool {
    group_selector.is_some_and(|raw| {
        let lower = raw.trim().to_ascii_lowercase();
        lower == "group:3p"
            || lower == "3p"
            || lower.ends_with(":3p")
            || lower.contains("claude")
            || lower.contains("gpt")
    })
}

fn value_f64(v: &Value) -> Option<f64> {
    if let Some(n) = v.as_f64() {
        return n.is_finite().then_some(n);
    }
    v.as_str()
        .and_then(|s| s.trim().trim_end_matches('%').parse::<f64>().ok())
        .filter(|n| n.is_finite())
}

fn group_matches_3p(group: &Value) -> bool {
    let name = group
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_ascii_lowercase();
    if name.contains("claude") || name.contains("gpt") || name.contains("3p") {
        return true;
    }
    group
        .get("buckets")
        .and_then(Value::as_array)
        .is_some_and(|buckets| {
            buckets.iter().any(|b| {
                b.get("id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| id.to_ascii_lowercase().starts_with("3p"))
            })
        })
}

fn group_matches_gemini(group: &Value) -> bool {
    let name = group
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_ascii_lowercase();
    if name.contains("gemini") {
        return true;
    }
    group
        .get("buckets")
        .and_then(Value::as_array)
        .is_some_and(|buckets| {
            buckets.iter().any(|b| {
                b.get("id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| id.to_ascii_lowercase().starts_with("gemini"))
            })
        })
}

fn is_bucket_window(bucket: &Value, expected_window: &str, id_suffix: &str) -> bool {
    if let Some(w) = bucket.get("window").and_then(Value::as_str)
        && w.trim().eq_ignore_ascii_case(expected_window)
    {
        return true;
    }
    bucket
        .get("id")
        .and_then(Value::as_str)
        .is_some_and(|id| id.trim().to_ascii_lowercase().ends_with(id_suffix))
}

fn bucket_remaining_ratio(bucket: &Value) -> Option<f32> {
    let raw = bucket
        .get("remaining_fraction")
        .or_else(|| bucket.get("remaining_ratio"))
        .and_then(value_f64)?;
    let frac = if raw > 1.0 { raw / 100.0 } else { raw };
    Some(frac.clamp(0.0, 1.0) as f32)
}

fn bucket_reset_text(bucket: &Value, now_unix_secs: i64) -> String {
    for key in ["reset_time", "resets_at", "reset_at"] {
        if let Some(ts) = bucket.get(key).and_then(parse_reset_value) {
            return format_reset_countdown(ts, now_unix_secs);
        }
    }
    String::new()
}

/// Pure parser for `agy usage --json` output.
///
/// Selects `"Claude and GPT models"` when `group_selector` indicates `3p` (`"group:3p"`, `"3p"`,
/// `"...:3p"`, `"claude"`), otherwise selects `"Gemini Models"`.
pub fn parse_agy_usage_json(
    value: &Value,
    group_selector: Option<&str>,
    now_unix_secs: i64,
) -> Result<ParsedLocalQuota, String> {
    if let Some(status) = value.get("status").and_then(Value::as_str)
        && !status.trim().eq_ignore_ascii_case("SUCCESS")
    {
        return Err(format!(
            "Antigravity CLI 返回非成功状态 ({})，请先登录",
            status.trim()
        ));
    }

    let groups = value
        .get("command")
        .and_then(|c| c.get("data"))
        .and_then(|d| d.get("groups"))
        .or_else(|| value.get("data").and_then(|d| d.get("groups")))
        .or_else(|| value.get("groups"))
        .and_then(Value::as_array)
        .filter(|arr| !arr.is_empty())
        .ok_or_else(|| "Antigravity CLI 输出缺少额度分组数据".to_owned())?;

    if wants_unified_all_groups(group_selector) {
        let mut bars = Vec::with_capacity(4);
        let gemini_5h = groups
            .iter()
            .find(|g| group_matches_gemini(g))
            .and_then(|g| {
                build_group_window_bars(
                    g,
                    "Gemini",
                    AiProviderKind::Gemini.default_accent_rgb(),
                    now_unix_secs,
                    &mut bars,
                )
            });
        let third_party_5h = groups
            .iter()
            .find(|g| group_matches_3p(g))
            .and_then(|g| {
                build_group_window_bars(
                    g,
                    "Claude & GPT",
                    AiProviderKind::Claude.default_accent_rgb(),
                    now_unix_secs,
                    &mut bars,
                )
            });
        if !bars.is_empty() {
            let primary_ratio = match (gemini_5h, third_party_5h) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (Some(a), None) | (None, Some(a)) => Some(a),
                (None, None) => bars.first().map(|b| b.remaining_01),
            };
            let primary_text = primary_ratio
                .map(|r| format!("5h 剩余 {}%", (r * 100.0).round() as u32))
                .unwrap_or_else(|| "Antigravity".to_owned());
            let reset_text = bars
                .iter()
                .find(|b| !b.reset_countdown_text.is_empty())
                .map(|b| b.reset_countdown_text.clone())
                .unwrap_or_default();
            return Ok(ParsedLocalQuota {
                primary_remaining_01: primary_ratio,
                primary_text,
                secondary_text: String::new(),
                reset_countdown_text: reset_text,
                quota_bars: bars,
            });
        }
    }

    let want_3p = wants_third_party_group(group_selector);
    let group = if want_3p {
        groups
            .iter()
            .find(|g| group_matches_3p(g))
            .ok_or_else(|| "Antigravity CLI 未返回 Claude/GPT 分组额度".to_owned())?
    } else {
        groups
            .iter()
            .find(|g| group_matches_gemini(g))
            .or_else(|| groups.first())
            .ok_or_else(|| "Antigravity CLI 未返回 Gemini 分组额度".to_owned())?
    };

    let group_name = group
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(if want_3p {
            "Claude and GPT models"
        } else {
            "Gemini Models"
        });

    let buckets = group
        .get("buckets")
        .and_then(Value::as_array)
        .filter(|b| !b.is_empty())
        .ok_or_else(|| format!("Antigravity 分组 {group_name} 缺少额度桶数据"))?;

    let five_hour = buckets
        .iter()
        .find(|b| is_bucket_window(b, "5h", "-5h"));
    let weekly = buckets
        .iter()
        .find(|b| is_bucket_window(b, "weekly", "-weekly"));

    if let Some(b5) = five_hour
        && let Some(r5) = bucket_remaining_ratio(b5)
    {
        let secondary = weekly
            .and_then(bucket_remaining_ratio)
            .map(|rw| format!("周额度 {}%", (rw * 100.0).round() as u32))
            .unwrap_or_else(|| group_name.to_owned());
        let mut reset = bucket_reset_text(b5, now_unix_secs);
        if reset.is_empty()
            && let Some(bw) = weekly
        {
            reset = bucket_reset_text(bw, now_unix_secs);
        }
        return Ok(ParsedLocalQuota {
            primary_remaining_01: Some(r5),
            primary_text: format!("5h 剩余 {}%", (r5 * 100.0).round() as u32),
            secondary_text: secondary,
            reset_countdown_text: reset,
            quota_bars: Vec::new(),
        });
    }

    if let Some(bw) = weekly
        && let Some(rw) = bucket_remaining_ratio(bw)
    {
        return Ok(ParsedLocalQuota {
            primary_remaining_01: Some(rw),
            primary_text: format!("周额度 {}%", (rw * 100.0).round() as u32),
            secondary_text: group_name.to_owned(),
            reset_countdown_text: bucket_reset_text(bw, now_unix_secs),
            quota_bars: Vec::new(),
        });
    }

    Err(format!("Antigravity 分组 {group_name} 缺少可解析的剩余额度"))
}

fn run_agy_usage_command(exe: &PathBuf) -> Result<Value, String> {
    let mut child = Command::new(exe)
        .args(["usage", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("无法启动 agy CLI: {e}"))?;

    let stdout = child.stdout.take();
    let join_handle = std::thread::spawn(move || -> Vec<u8> {
        let mut buf = Vec::new();
        if let Some(out) = stdout {
            let _ = out.take(MAX_AGY_STDOUT_BYTES).read_to_end(&mut buf);
        }
        buf
    });

    let deadline = Instant::now() + AGY_CMD_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(exit)) => break exit,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = join_handle.join();
                    return Err("agy usage 查询超时（8s）".to_owned());
                }
                std::thread::sleep(AGY_POLL_STEP);
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = join_handle.join();
                return Err(format!("等待 agy usage 退出失败: {e}"));
            }
        }
    };

    let bytes = join_handle.join().unwrap_or_default();
    if !status.success() {
        return Err(format!(
            "agy usage 执行失败 (exit {:?})，请确认 Antigravity CLI 已登录",
            status.code()
        ));
    }

    serde_json::from_slice::<Value>(&bytes)
        .map_err(|e| format!("解析 agy usage JSON 输出失败: {e}"))
}

/// Fetches (or returns the 15s cached) `agy usage --json` payload.
///
/// Returns `Ok(None)` if `agy.exe` is not installed locally so callers can fall back to local
/// cache files cleanly.
pub(crate) fn fetch_agy_usage_cached() -> Result<Option<Value>, String> {
    let Some(exe) = find_agy_executable() else {
        return Ok(None);
    };

    let cache = AGY_USAGE_CACHE.get_or_init(|| Mutex::new(None));
    {
        let guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(ref cached) = *guard
            && cached.fetched_at.elapsed() < AGY_CACHE_TTL
        {
            return Ok(Some(cached.payload.clone()));
        }
    }

    let payload = run_agy_usage_command(&exe)?;
    {
        let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(CachedAgyUsage {
            fetched_at: Instant::now(),
            payload: payload.clone(),
        });
    }
    Ok(Some(payload))
}
