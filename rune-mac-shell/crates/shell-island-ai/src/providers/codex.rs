//! Read-only Codex CLI & Desktop quota parsing, local cache/rollout probing,
//! `codex app-server` (`account/rateLimits/read`) JSON-RPC querying, and read-only
//! ChatGPT `wham/usage` fallback.
//!
//! Safety invariant: strictly read-only. Never creates, modifies, or deletes any file under
//! `~/.codex` or third-party Codex Desktop directories, and never logs OAuth tokens.

use std::fs;
use std::io::{BufRead as _, BufReader, Write as _};
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

use serde_json::Value;
use shell_island_core::{AiProviderKind, AiQuotaBar};

use crate::adapter::{
    format_duration_secs, format_reset_countdown, http_get_json, parse_reset_value,
};
use crate::providers::local_clients::{
    ParsedLocalQuota, build_candidate_paths, check_session_expired, extract_window_remaining,
    find_reset_text, join_window_secondary, read_first_parseable_json, value_f64,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CODEX_APP_SERVER_TIMEOUT: Duration = Duration::from_secs(6);
const CODEX_LIVE_CACHE_TTL: Duration = Duration::from_secs(15);
const MAX_APP_SERVER_LINES: usize = 64;
const WHAM_USAGE_URL: &str = "https://chatgpt.com/backend-api/wham/usage";

struct CachedCodexUsage {
    fetched_at: Instant,
    payload: Value,
}

static CODEX_APP_SERVER_CACHE: OnceLock<Mutex<Option<CachedCodexUsage>>> = OnceLock::new();
static CODEX_WHAM_CACHE: OnceLock<Mutex<Option<CachedCodexUsage>>> = OnceLock::new();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CodexWindowKind {
    FiveHour,
    Weekly,
    CustomHours(u64),
    CustomDays(u64),
}

impl CodexWindowKind {
    fn bar_label(self) -> String {
        match self {
            Self::FiveHour => "5h".to_owned(),
            Self::Weekly => "周额度".to_owned(),
            Self::CustomHours(h) => format!("{h}h"),
            Self::CustomDays(d) => format!("{d}d"),
        }
    }

    fn primary_text(self, pct: u32) -> String {
        match self {
            Self::FiveHour => format!("5h 剩余 {pct}%"),
            Self::Weekly => format!("周额度 {pct}%"),
            Self::CustomHours(h) => format!("{h}h 剩余 {pct}%"),
            Self::CustomDays(d) => format!("{d}d 剩余 {pct}%"),
        }
    }

    fn is_weekly(self) -> bool {
        matches!(self, Self::Weekly)
    }
}

#[derive(Debug, Clone, PartialEq)]
struct CodexQuotaWindow {
    remaining_01: f32,
    reset_text: String,
    kind: CodexWindowKind,
}

fn env_dir(primary: &str, fallback: Option<&str>) -> Option<PathBuf> {
    std::env::var_os(primary)
        .or_else(|| fallback.and_then(std::env::var_os))
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

/// Returns `$CODEX_HOME` if set and non-empty, otherwise `%USERPROFILE%\.codex`.
pub(crate) fn codex_home_dir() -> Option<PathBuf> {
    env_dir("CODEX_HOME", None)
        .or_else(|| env_dir("USERPROFILE", Some("HOME")).map(|h| h.join(".codex")))
}

/// Returns candidate read-only Codex CLI and Desktop quota cache JSON paths.
pub(crate) fn codex_candidate_paths() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(codex_home) = env_dir("CODEX_HOME", None) {
        for name in ["quota.json", "usage.json", "rate_limits.json"] {
            out.push(codex_home.join(name));
        }
    }
    let standard = build_candidate_paths(
        None,
        &[
            &[".codex", "quota.json"],
            &[".codex", "usage.json"],
            &[".codex", "rate_limits.json"],
        ],
        &[
            &["Codex", "quota.json"],
            &["Codex", "usage.json"],
            &["Codex", "rate_limits.json"],
            &["OpenAI", "Codex", "quota.json"],
            &["OpenAI", "Codex", "usage.json"],
            &["OpenAI", "Codex", "rate_limits.json"],
        ],
        &[
            &["Codex", "quota.json"],
            &["Codex", "usage.json"],
            &["Codex", "rate_limits.json"],
            &["OpenAI", "Codex", "quota.json"],
            &["OpenAI", "Codex", "usage.json"],
            &["OpenAI", "Codex", "rate_limits.json"],
        ],
    );
    for path in standard {
        if !out.contains(&path) {
            out.push(path);
        }
    }
    out
}

fn extract_window_minutes(obj: &Value) -> Option<u64> {
    for key in [
        "window_minutes",
        "windowMinutes",
        "window_duration_mins",
        "windowDurationMins",
        "duration_minutes",
        "durationMinutes",
    ] {
        if let Some(mins) = obj.get(key).and_then(value_f64).filter(|&v| v > 0.0) {
            return Some(mins.round() as u64);
        }
    }
    for key in [
        "limit_window_seconds",
        "limitWindowSeconds",
        "window_seconds",
        "windowSeconds",
    ] {
        if let Some(secs) = obj.get(key).and_then(value_f64).filter(|&v| v > 0.0) {
            return Some((secs / 60.0).round().max(1.0) as u64);
        }
    }
    None
}

fn classify_window_kind_from_hint(raw: &str) -> Option<CodexWindowKind> {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }
    if lower.contains("week") || lower.contains("7d") || lower.contains("seven_day") {
        return Some(CodexWindowKind::Weekly);
    }
    if lower.contains("5h")
        || lower.contains("five_hour")
        || lower.contains("five-hour")
        || lower == "session"
        || lower == "short_term"
    {
        return Some(CodexWindowKind::FiveHour);
    }
    None
}

fn classify_window_kind(obj: &Value, default_kind: CodexWindowKind) -> CodexWindowKind {
    for key in ["window", "kind", "name", "label", "period", "id"] {
        if let Some(s) = obj.get(key).and_then(Value::as_str)
            && let Some(kind) = classify_window_kind_from_hint(s)
        {
            return kind;
        }
    }
    if let Some(mins) = extract_window_minutes(obj) {
        if mins >= 5 * 24 * 60 {
            return CodexWindowKind::Weekly;
        }
        if (240..=360).contains(&mins) {
            return CodexWindowKind::FiveHour;
        }
        if mins >= 24 * 60 && mins.is_multiple_of(24 * 60) {
            return CodexWindowKind::CustomDays(mins / (24 * 60));
        }
        if mins >= 60 {
            return CodexWindowKind::CustomHours((mins + 30) / 60);
        }
    }
    default_kind
}

fn find_codex_reset_text(value: &Value, now_unix_secs: i64) -> String {
    let base = find_reset_text(value, now_unix_secs);
    if !base.is_empty() {
        return base;
    }
    for key in [
        "resetsAt",
        "resetAt",
        "reset_time",
        "resetTime",
        "nextResetAt",
        "nextResetUnix",
    ] {
        if let Some(ts) = value.get(key).and_then(parse_reset_value) {
            return format_reset_countdown(ts, now_unix_secs);
        }
    }
    for key in ["resetsInSeconds", "resetAfterSeconds"] {
        if let Some(secs) = value.get(key).and_then(value_f64).filter(|&s| s > 0.0) {
            return format_duration_secs(secs.round() as i64);
        }
    }
    String::new()
}

fn parse_window_object(
    obj: &Value,
    default_kind: CodexWindowKind,
    now_unix_secs: i64,
) -> Option<CodexQuotaWindow> {
    if !obj.is_object() {
        return None;
    }
    let remaining_01 = extract_window_remaining(obj)?;
    let kind = classify_window_kind(obj, default_kind);
    let reset_text = find_codex_reset_text(obj, now_unix_secs);
    Some(CodexQuotaWindow {
        remaining_01,
        reset_text,
        kind,
    })
}

fn resolve_codex_limits_root(value: &Value) -> &Value {
    let result = value.get("result").unwrap_or(value);
    let payload = result.get("payload").unwrap_or(result);
    let data = payload.get("data").unwrap_or(payload);

    for container in [data, payload, result, value] {
        for key in ["rate_limits", "rateLimits", "rate_limit", "rateLimit"] {
            if let Some(found) = container.get(key).filter(|v| v.is_object()) {
                return found;
            }
        }
        for map_key in ["rateLimitsByLimitId", "rate_limits_by_limit_id"] {
            if let Some(map) = container.get(map_key).and_then(Value::as_object) {
                if let Some(codex_entry) = map.get("codex").filter(|v| v.is_object()) {
                    return codex_entry;
                }
                if let Some(first) = map.values().find(|v| v.is_object()) {
                    return first;
                }
            }
        }
    }
    data
}

fn extract_plan_name(value: &Value, limits: &Value) -> Option<String> {
    let result = value.get("result");
    let payload = value.get("payload");
    let data = value.get("data");
    let containers = [Some(limits), data, payload, result, Some(value)];
    for container in containers.into_iter().flatten() {
        for key in ["plan_type", "planType", "plan", "tier"] {
            if let Some(raw) = container
                .get(key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let formatted = match raw.to_ascii_lowercase().as_str() {
                    "pro" => "Pro".to_owned(),
                    "plus" => "Plus".to_owned(),
                    "team" => "Team".to_owned(),
                    "enterprise" => "Enterprise".to_owned(),
                    "free" => "Free".to_owned(),
                    _ => raw.to_owned(),
                };
                return Some(formatted);
            }
        }
    }
    None
}

fn assign_codex_window(
    short_win: &mut Option<CodexQuotaWindow>,
    weekly_win: &mut Option<CodexQuotaWindow>,
    win: CodexQuotaWindow,
) {
    if win.kind.is_weekly() {
        if weekly_win.is_none() {
            *weekly_win = Some(win);
        }
    } else if short_win.is_none() {
        *short_win = Some(win);
    } else if weekly_win.is_none() {
        *weekly_win = Some(win);
    }
}

fn extract_codex_windows(
    limits: &Value,
    now_unix_secs: i64,
) -> (Option<CodexQuotaWindow>, Option<CodexQuotaWindow>) {
    let primary_keys = [
        "primary",
        "primary_window",
        "primaryWindow",
        "five_hour",
        "fiveHour",
        "session",
        "short_term",
        "shortTerm",
    ];
    let secondary_keys = [
        "secondary",
        "secondary_window",
        "secondaryWindow",
        "weekly",
        "seven_day",
        "sevenDay",
        "week",
        "long_term",
        "longTerm",
    ];

    let mut short_win: Option<CodexQuotaWindow> = None;
    let mut weekly_win: Option<CodexQuotaWindow> = None;

    for key in primary_keys {
        if let Some(obj) = limits.get(key)
            && let Some(win) = parse_window_object(obj, CodexWindowKind::FiveHour, now_unix_secs)
        {
            assign_codex_window(&mut short_win, &mut weekly_win, win);
            break;
        }
    }
    for key in secondary_keys {
        if let Some(obj) = limits.get(key)
            && let Some(win) = parse_window_object(obj, CodexWindowKind::Weekly, now_unix_secs)
        {
            assign_codex_window(&mut short_win, &mut weekly_win, win);
            break;
        }
    }

    if short_win.is_none() && weekly_win.is_none() {
        for arr_key in ["windows", "limits", "buckets"] {
            if let Some(arr) = limits.get(arr_key).and_then(Value::as_array) {
                for (idx, item) in arr.iter().enumerate() {
                    let default_kind = if idx == 0 {
                        CodexWindowKind::FiveHour
                    } else {
                        CodexWindowKind::Weekly
                    };
                    if let Some(win) = parse_window_object(item, default_kind, now_unix_secs) {
                        assign_codex_window(&mut short_win, &mut weekly_win, win);
                    }
                }
                if short_win.is_some() || weekly_win.is_some() {
                    break;
                }
            }
        }
    }

    if short_win.is_none()
        && weekly_win.is_none()
        && let Some(win) = parse_window_object(limits, CodexWindowKind::FiveHour, now_unix_secs)
    {
        assign_codex_window(&mut short_win, &mut weekly_win, win);
    }

    (short_win, weekly_win)
}

fn build_codex_bar(win: &CodexQuotaWindow) -> AiQuotaBar {
    let clamped = win.remaining_01.clamp(0.0, 1.0);
    AiQuotaBar {
        label: win.kind.bar_label(),
        remaining_01: clamped,
        percent_text: format!("{}%", (clamped * 100.0).round() as u32),
        reset_countdown_text: win.reset_text.clone(),
        accent_rgb: None,
    }
}

/// Parses Codex CLI / Desktop quota cache, rollout `rate_limits`, `codex app-server`
/// `account/rateLimits/read` JSON-RPC output, and ChatGPT `wham/usage` responses.
///
/// Supports dual-window plans (5h + weekly, e.g. Plus) and weekly-only plans (e.g. Pro where
/// `primary` is `null` or carries a 7-day window duration).
pub fn parse_codex_cache_json(
    value: &Value,
    now_unix_secs: i64,
) -> Result<ParsedLocalQuota, String> {
    check_session_expired(value, AiProviderKind::Codex)?;
    if let Some(err_obj) = value.get("error").filter(|v| v.is_object()) {
        let msg = err_obj
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("Codex 返回错误");
        return Err(msg.to_owned());
    }

    let limits = resolve_codex_limits_root(value);
    let (short_win, weekly_win) = extract_codex_windows(limits, now_unix_secs);
    let fallback_reset = {
        let r = find_codex_reset_text(limits, now_unix_secs);
        if r.is_empty() {
            find_codex_reset_text(value, now_unix_secs)
        } else {
            r
        }
    };
    let plan = extract_plan_name(value, limits);
    let plan_ref = plan.as_deref();

    match (short_win, weekly_win) {
        (Some(mut short), Some(weekly)) => {
            if short.reset_text.is_empty() {
                short.reset_text = fallback_reset;
            }
            let primary_pct = (short.remaining_01 * 100.0).round() as u32;
            let reset = if !short.reset_text.is_empty() {
                short.reset_text.clone()
            } else {
                weekly.reset_text.clone()
            };
            let bars = vec![build_codex_bar(&short), build_codex_bar(&weekly)];
            Ok(ParsedLocalQuota {
                primary_remaining_01: Some(short.remaining_01),
                primary_text: short.kind.primary_text(primary_pct),
                secondary_text: join_window_secondary(Some(weekly.remaining_01), plan_ref, "Codex"),
                reset_countdown_text: reset,
                quota_bars: bars,
            })
        }
        (Some(mut short), None) => {
            if short.reset_text.is_empty() {
                short.reset_text = fallback_reset;
            }
            let pct = (short.remaining_01 * 100.0).round() as u32;
            let bar = build_codex_bar(&short);
            Ok(ParsedLocalQuota {
                primary_remaining_01: Some(short.remaining_01),
                primary_text: short.kind.primary_text(pct),
                secondary_text: join_window_secondary(None, plan_ref, "Codex"),
                reset_countdown_text: short.reset_text,
                quota_bars: vec![bar],
            })
        }
        (None, Some(mut weekly)) => {
            if weekly.reset_text.is_empty() {
                weekly.reset_text = fallback_reset;
            }
            let pct = (weekly.remaining_01 * 100.0).round() as u32;
            let bar = build_codex_bar(&weekly);
            Ok(ParsedLocalQuota {
                primary_remaining_01: Some(weekly.remaining_01),
                primary_text: weekly.kind.primary_text(pct),
                secondary_text: join_window_secondary(None, plan_ref, "Codex"),
                reset_countdown_text: weekly.reset_text,
                quota_bars: vec![bar],
            })
        }
        (None, None) => Err("Codex 本地缓存缺少套餐额度比率字段".to_owned()),
    }
}

fn is_sandbox_helper_path(path: &Path) -> bool {
    path.components().any(|c| {
        c.as_os_str()
            .to_str()
            .is_some_and(|s| s.eq_ignore_ascii_case(".sandbox-bin"))
    })
}

/// Locates the main `codex` CLI executable (`codex.exe` or `codex.cmd`) on Windows, skipping
/// internal `.sandbox-bin` helpers.
pub fn find_codex_executable() -> Option<PathBuf> {
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            if is_sandbox_helper_path(&dir) {
                continue;
            }
            for name in ["codex.exe", "codex.cmd"] {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    if let Some(appdata) = env_dir("APPDATA", None) {
        let npm_cmd = appdata.join("npm").join("codex.cmd");
        if npm_cmd.is_file() {
            return Some(npm_cmd);
        }
    }
    if let Some(local) = env_dir("LOCALAPPDATA", None) {
        for rel in [
            ["Programs", "Codex", "codex.exe"].as_slice(),
            ["codex", "bin", "codex.exe"].as_slice(),
        ] {
            let mut candidate = local.clone();
            for seg in rel {
                candidate.push(seg);
            }
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    if let Some(home) = env_dir("USERPROFILE", Some("HOME")) {
        let cargo_bin = home.join(".cargo").join("bin").join("codex.exe");
        if cargo_bin.is_file() {
            return Some(cargo_bin);
        }
    }
    None
}

fn spawn_codex_app_server(exe: &Path) -> Result<std::process::Child, String> {
    let is_batch = exe
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
    let mut cmd = if is_batch {
        let mut c = Command::new("cmd.exe");
        c.args(["/d", "/s", "/c"])
            .arg(exe)
            .arg("app-server");
        c
    } else {
        let mut c = Command::new(exe);
        c.arg("app-server");
        c
    };
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("无法启动 codex app-server: {e}"))
}

fn run_codex_app_server_rate_limits(exe: &Path) -> Result<Value, String> {
    let mut child = spawn_codex_app_server(exe)?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "无法打开 codex app-server stdin".to_owned())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "无法打开 codex app-server stdout".to_owned())?;

    let init_req = concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"clientInfo":{"name":"nanodock","version":""#,
        env!("CARGO_PKG_VERSION"),
        r#""}}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":2,"method":"account/rateLimits/read","params":{}}"#,
        "\n"
    );
    if let Err(err) = stdin.write_all(init_req.as_bytes()).and_then(|()| stdin.flush()) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("写入 codex app-server 请求失败: {err}"));
    }

    let (tx, rx) = mpsc::sync_channel::<Result<Value, String>>(1);
    std::thread::spawn(move || {
        let reader = BufReader::new(stdout);
        for line in reader.lines().take(MAX_APP_SERVER_LINES) {
            let Ok(raw) = line else {
                break;
            };
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
                continue;
            };
            if val.get("id").and_then(Value::as_i64) == Some(2) {
                let _ = tx.send(Ok(val));
                return;
            }
        }
        let _ = tx.send(Err("codex app-server 未返回额度响应".to_owned()));
    });

    let outcome = match rx.recv_timeout(CODEX_APP_SERVER_TIMEOUT) {
        Ok(res) => res,
        Err(_) => Err("codex app-server 查询超时".to_owned()),
    };
    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();
    outcome
}

/// Queries `codex app-server` (`account/rateLimits/read`) with a 15-second in-memory cache.
pub(crate) fn fetch_codex_app_server_cached() -> Result<Option<Value>, String> {
    let Some(exe) = find_codex_executable() else {
        return Ok(None);
    };
    let cache = CODEX_APP_SERVER_CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cache.lock()
        && let Some(cached) = guard.as_ref()
        && cached.fetched_at.elapsed() < CODEX_LIVE_CACHE_TTL
    {
        return Ok(Some(cached.payload.clone()));
    }
    let val = run_codex_app_server_rate_limits(&exe)?;
    if val.get("error").is_none()
        && let Ok(mut guard) = cache.lock()
    {
        *guard = Some(CachedCodexUsage {
            fetched_at: Instant::now(),
            payload: val.clone(),
        });
    }
    Ok(Some(val))
}

#[derive(Debug, Clone)]
struct CodexAuthToken {
    access_token: String,
    account_id: Option<String>,
}

fn read_codex_auth_token(codex_dir: &Path) -> Option<CodexAuthToken> {
    let path = codex_dir.join("auth.json");
    if !path.is_file() {
        return None;
    }
    let raw = fs::read(path).ok()?;
    let stripped = raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&raw);
    let val = serde_json::from_slice::<Value>(stripped).ok()?;
    let tokens = val.get("tokens").unwrap_or(&val);
    let access_token = tokens
        .get("access_token")
        .or_else(|| tokens.get("accessToken"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_owned();
    let account_id = tokens
        .get("account_id")
        .or_else(|| tokens.get("accountId"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    Some(CodexAuthToken {
        access_token,
        account_id,
    })
}

/// Queries ChatGPT's read-only `wham/usage` endpoint using the local `~/.codex/auth.json`
/// OAuth token (cached 15s in memory). Returns `Ok(None)` when `auth.json` has no OAuth token.
pub(crate) fn fetch_codex_wham_usage_cached() -> Result<Option<Value>, String> {
    let Some(dir) = codex_home_dir() else {
        return Ok(None);
    };
    let Some(auth) = read_codex_auth_token(&dir) else {
        return Ok(None);
    };
    let cache = CODEX_WHAM_CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cache.lock()
        && let Some(cached) = guard.as_ref()
        && cached.fetched_at.elapsed() < CODEX_LIVE_CACHE_TTL
    {
        return Ok(Some(cached.payload.clone()));
    }

    let bearer = format!("Bearer {}", auth.access_token);
    let mut headers: Vec<(&str, &str)> = vec![("Authorization", bearer.as_str())];
    if let Some(ref acc_id) = auth.account_id {
        headers.push(("ChatGPT-Account-Id", acc_id.as_str()));
    }
    let (status, json) = http_get_json(WHAM_USAGE_URL, &headers, false)?;
    if status == 401 || status == 403 {
        return Err("Codex 登录态已过期，请重新运行 codex login".to_owned());
    }
    if status >= 400 {
        return Err(format!("Codex 官方用量接口返回 HTTP {status}"));
    }
    if let Ok(mut guard) = cache.lock() {
        *guard = Some(CachedCodexUsage {
            fetched_at: Instant::now(),
            payload: json.clone(),
        });
    }
    Ok(Some(json))
}

/// Fast non-network local presence check for Codex auto-discovery (`discover_local_ai_accounts`).
pub(crate) fn has_codex_local_source(now_unix_secs: i64) -> bool {
    let paths = codex_candidate_paths();
    if read_first_parseable_json(&paths, now_unix_secs, parse_codex_cache_json)
        .0
        .is_some()
    {
        return true;
    }
    if let Some(dir) = codex_home_dir() {
        if crate::providers::local_probe::probe_codex_local_dir(&dir, now_unix_secs).is_some() {
            return true;
        }
        if read_codex_auth_token(&dir).is_some() {
            return true;
        }
        if find_codex_executable().is_some()
            && (dir.join("config.toml").is_file() || dir.join(".codex-global-state.json").is_file())
        {
            return true;
        }
    }
    false
}

#[cfg(test)]
#[path = "codex_tests.rs"]
mod tests;
