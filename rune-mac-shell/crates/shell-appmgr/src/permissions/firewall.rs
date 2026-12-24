//! Windows Firewall outbound application block rule management (`netsh advfirewall`).

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::model::{AppMgrError, AppMgrResult, AppRecord, FirewallRuleState};
use crate::system_tools::system32_tool_path;

/// Canonical prefix for all outbound firewall rules managed by NanoAppManager.
pub const FIREWALL_RULE_PREFIX: &str = "NanoAppManager Block - ";

const MAX_SANITIZED_NAME_LEN: usize = 48;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Builds the deterministic, sanitized Windows Firewall rule name for an application executable:
/// `NanoAppManager Block - <sanitized_name> (<hash>)`.
pub fn build_firewall_rule_name(app_id: &str, exe_path: &Path) -> String {
    let raw_label = if app_id.trim().is_empty() {
        exe_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("App")
    } else {
        app_id
    };
    let sanitized = sanitize_rule_label(raw_label);
    let hash = compute_rule_hash(app_id, exe_path);
    format!("{FIREWALL_RULE_PREFIX}{sanitized} ({hash:08x})")
}

/// Queries outbound Windows Firewall rules created with the `NanoAppManager Block - ` prefix.
///
/// Degrades gracefully to an empty list when `netsh` fails or lacks permissions.
pub fn query_blocked_apps(apps: &[AppRecord]) -> Vec<FirewallRuleState> {
    let Ok(output) = run_netsh(&[
        "advfirewall",
        "firewall",
        "show",
        "rule",
        "name=all",
        "dir=out",
        "verbose",
    ]) else {
        return Vec::new();
    };

    if !output.status.success() {
        return Vec::new();
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed = parse_netsh_outbound_block_rules(&stdout);

    parsed
        .into_iter()
        .map(|(rule_name, program_path)| {
            let matched = match_app_for_rule(apps, &rule_name, &program_path);
            let app_id = matched
                .map(|a| a.id.clone())
                .unwrap_or_else(|| rule_name.clone());
            FirewallRuleState {
                app_id,
                executable_path: program_path,
                rule_name,
                blocked: true,
            }
        })
        .collect()
}

/// Adds or removes an outbound Windows Firewall block rule for the given application executable.
///
/// Converts access-denied / elevation errors from `netsh` into `AppMgrError::ElevationRequired`
/// so the caller can trigger on-demand UAC elevation.
pub fn set_app_firewall_block(
    app_id: &str,
    exe_path: &Path,
    blocked: bool,
) -> AppMgrResult<FirewallRuleState> {
    validate_firewall_exe_path(exe_path)?;
    let rule_name = build_firewall_rule_name(app_id, exe_path);
    let name_arg = format!("name={rule_name}");

    if blocked {
        // Best-effort cleanup of any stale duplicate rule with the same name before adding.
        let _ = run_netsh(&[
            "advfirewall",
            "firewall",
            "delete",
            "rule",
            &name_arg,
            "dir=out",
        ]);

        let program_arg = format!("program={}", exe_path.display());
        let output = run_netsh(&[
            "advfirewall",
            "firewall",
            "add",
            "rule",
            &name_arg,
            "dir=out",
            "action=block",
            &program_arg,
            "enable=yes",
        ])?;
        check_netsh_result(&output, false)?;
    } else {
        let output = run_netsh(&[
            "advfirewall",
            "firewall",
            "delete",
            "rule",
            &name_arg,
            "dir=out",
        ])?;
        check_netsh_result(&output, true)?;
    }

    Ok(FirewallRuleState {
        app_id: app_id.to_string(),
        executable_path: exe_path.to_path_buf(),
        rule_name,
        blocked,
    })
}

/// Parses `netsh advfirewall firewall show rule name=all dir=out verbose` output (English or
/// localized Chinese) and extracts active outbound block rules matching `FIREWALL_RULE_PREFIX`.
pub(crate) fn parse_netsh_outbound_block_rules(stdout: &str) -> Vec<(String, PathBuf)> {
    let mut results = Vec::new();
    let mut current_name: Option<String> = None;
    let mut current_program: Option<PathBuf> = None;
    let mut current_enabled = true;
    let mut current_block = true;

    let flush = |name: &mut Option<String>,
                 program: &mut Option<PathBuf>,
                 enabled: bool,
                 is_block: bool,
                 out: &mut Vec<(String, PathBuf)>| {
        if let Some(rule_name) = name.take()
            && enabled
            && is_block
        {
            let exe = program.take().unwrap_or_default();
            out.push((rule_name, exe));
        } else {
            *program = None;
        }
    };

    for raw_line in stdout.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            flush(
                &mut current_name,
                &mut current_program,
                current_enabled,
                current_block,
                &mut results,
            );
            current_enabled = true;
            current_block = true;
            continue;
        }

        let Some((key, val)) = split_netsh_kv(line) else {
            continue;
        };

        if val.starts_with(FIREWALL_RULE_PREFIX) {
            flush(
                &mut current_name,
                &mut current_program,
                current_enabled,
                current_block,
                &mut results,
            );
            current_name = Some(val.to_string());
            current_enabled = true;
            current_block = true;
            continue;
        }

        if current_name.is_none() {
            continue;
        }

        if is_enabled_field(key) {
            current_enabled = val.eq_ignore_ascii_case("Yes") || val == "是";
        } else if is_action_field(key) {
            current_block = val.eq_ignore_ascii_case("Block") || val == "阻止";
        } else if is_program_field(key) && !val.eq_ignore_ascii_case("Any") && val != "任何" {
            current_program = Some(PathBuf::from(val));
        }
    }

    flush(
        &mut current_name,
        &mut current_program,
        current_enabled,
        current_block,
        &mut results,
    );
    results
}

fn split_netsh_kv(line: &str) -> Option<(&str, &str)> {
    let (key, val) = line.split_once(':').or_else(|| line.split_once('：'))?;
    Some((key.trim(), val.trim()))
}

fn is_enabled_field(key: &str) -> bool {
    key.eq_ignore_ascii_case("Enabled") || key == "已启用"
}

fn is_action_field(key: &str) -> bool {
    key.eq_ignore_ascii_case("Action") || key == "操作"
}

fn is_program_field(key: &str) -> bool {
    key.eq_ignore_ascii_case("Program") || key == "程序"
}

fn sanitize_rule_label(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(MAX_SANITIZED_NAME_LEN));
    let mut prev_space = false;

    for ch in raw.chars() {
        if out.len() >= MAX_SANITIZED_NAME_LEN {
            break;
        }
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.') {
            out.push(ch);
            prev_space = false;
        } else if ch.is_ascii_whitespace() {
            if !out.is_empty() && !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else if !prev_space && !out.is_empty() {
            out.push('_');
            prev_space = true;
        }
    }

    let trimmed = out.trim_matches(|c: char| c == ' ' || c == '_' || c == '.');
    if trimmed.is_empty() {
        "App".to_string()
    } else {
        trimmed.to_string()
    }
}

fn compute_rule_hash(app_id: &str, exe_path: &Path) -> u32 {
    const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0100_0000_01b3;

    let mut hash = FNV_OFFSET_BASIS;
    for b in app_id.trim().to_ascii_lowercase().as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash ^= 0xff;
    hash = hash.wrapping_mul(FNV_PRIME);

    let norm_exe = exe_path
        .to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase();
    for b in norm_exe.as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(FNV_PRIME);
    }

    ((hash >> 32) ^ hash) as u32
}

fn match_app_for_rule<'a>(
    apps: &'a [AppRecord],
    rule_name: &str,
    program_path: &Path,
) -> Option<&'a AppRecord> {
    let norm_prog = program_path
        .to_string_lossy()
        .replace('/', "\\")
        .to_ascii_lowercase();

    apps.iter().find(|app| {
        if let Some(exe) = app.executable_path.as_deref() {
            if build_firewall_rule_name(&app.id, exe).eq_ignore_ascii_case(rule_name) {
                return true;
            }
            let app_exe = exe
                .to_string_lossy()
                .replace('/', "\\")
                .to_ascii_lowercase();
            if !norm_prog.is_empty() && app_exe == norm_prog {
                return true;
            }
        }
        false
    })
}

fn validate_firewall_exe_path(exe_path: &Path) -> AppMgrResult<()> {
    let text = exe_path.to_string_lossy();
    if text.trim().is_empty() {
        return Err(AppMgrError::InvalidInput(
            "firewall executable path must not be empty".into(),
        ));
    }
    if text.chars().any(|c| c.is_control() || c == '"') {
        return Err(AppMgrError::InvalidInput(
            "firewall executable path contains invalid control or quote characters".into(),
        ));
    }
    Ok(())
}

fn run_netsh(args: &[&str]) -> AppMgrResult<std::process::Output> {
    let mut cmd = Command::new(system32_tool_path("netsh.exe"));
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.output()
        .map_err(|e| AppMgrError::Io(format!("failed to invoke netsh: {e}")))
}

pub(crate) fn check_netsh_result(
    output: &std::process::Output,
    allow_not_found: bool,
) -> AppMgrResult<()> {
    if output.status.success() {
        return Ok(());
    }

    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let lower = combined.to_ascii_lowercase();

    if allow_not_found
        && (lower.contains("no rules match")
            || combined.contains("找不到")
            || combined.contains("没有与指定标准相匹配的规则"))
    {
        return Ok(());
    }

    if is_elevation_error_text(&combined, &lower) {
        return Err(AppMgrError::ElevationRequired(
            "modifying Windows Firewall rules requires administrator privileges".into(),
        ));
    }

    Err(AppMgrError::CommandFailed(format!(
        "netsh exited with {:?}: {}",
        output.status.code(),
        combined.trim()
    )))
}

pub(crate) fn is_elevation_error_text(raw: &str, lower: &str) -> bool {
    lower.contains("requires elevation")
        || lower.contains("run as administrator")
        || lower.contains("access is denied")
        || lower.contains("permission denied")
        || raw.contains("需要提升")
        || raw.contains("管理员")
        || raw.contains("拒绝访问")
}
