//! Idempotent hook installer/uninstaller & detector for Claude Code, Codex, OpenCode,
//! PowerShell (pwsh 7 + existing WindowsPowerShell 5.1), and Git Bash.
//!
//! Preserves all unrelated settings & third-party hooks, keeps an untouched `.nanodock-backup`
//! on first edit, and writes atomically. Adapted from ReUI (`MIT OR Apache-2.0`).

use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};
use shell_island_core::AgentHookInstallStatus;

pub const BRIDGE_EXE_NAME: &str = "nanodock-bridge.exe";
pub const ASK_MODE_ARG: &str = "ask";
pub const ASK_MATCHER: &str = "AskUserQuestion|ExitPlanMode";
pub const LONG_COMMAND_MIN_SECS: u64 = 10;

const OPENCODE_PLUGIN_TEMPLATE: &str = include_str!("opencode-plugin.js");
const OPENCODE_PLUGIN_FILE: &str = "nanodock.js";
const SHELL_BEGIN: &str = "# >>> NanoDock: long commands >>>";
const SHELL_END: &str = "# <<< NanoDock: long commands <<<";

type HookEventSpec = (
    &'static str,
    Option<&'static str>,
    Option<u64>,
    bool,
    Option<&'static str>,
);

const CLAUDE_EVENTS: [HookEventSpec; 13] = [
    ("SessionStart", None, None, true, None),
    ("UserPromptSubmit", None, None, true, None),
    ("PreToolUse", Some("*"), None, true, None),
    ("PreToolUse", Some(ASK_MATCHER), Some(300), false, Some(ASK_MODE_ARG)),
    ("PostToolUse", Some("*"), None, true, None),
    ("PermissionRequest", Some("*"), Some(120), false, None),
    ("Elicitation", Some("*"), Some(300), false, None),
    ("Notification", None, None, true, None),
    ("SubagentStart", None, None, true, None),
    ("SubagentStop", None, None, true, None),
    ("Stop", None, None, true, None),
    ("StopFailure", None, None, true, None),
    ("SessionEnd", None, None, true, None),
];

const CODEX_EVENTS: [HookEventSpec; 9] = [
    ("SessionStart", None, None, true, None),
    ("UserPromptSubmit", None, None, true, None),
    ("PreToolUse", Some("*"), None, true, None),
    ("PostToolUse", Some("*"), None, true, None),
    ("PermissionRequest", Some("*"), Some(120), false, None),
    ("SubagentStart", None, None, true, None),
    ("SubagentStop", None, None, true, None),
    ("Stop", None, None, true, None),
    ("SessionEnd", None, None, true, None),
];

const POWERSHELL_HOOK: &str = r#"# Notifies NanoIsland when a command running >= __NANODOCK_MIN__s finishes.
if (-not $global:__nanodock_prompt) {
    $global:__nanodock_prompt = $function:prompt
    function global:prompt {
        $ok = $?; $code = $global:LASTEXITCODE
        $last = Get-History -Count 1
        if ($last -and $last.Id -ne $global:__nanodock_seen) {
            $global:__nanodock_seen = $last.Id
            $seconds = [int]($last.EndExecutionTime - $last.StartExecutionTime).TotalSeconds
            if ($seconds -ge __NANODOCK_MIN__) {
                $exit = if ($ok) { 0 } elseif ($code) { $code } else { 1 }
                $env:NANODOCK_COMMAND = $last.CommandLine
                try { & '__NANODOCK_BRIDGE__' finished --exit $exit --seconds $seconds --shell powershell 2>$null | Out-Null } catch {}
                Remove-Item Env:NANODOCK_COMMAND -ErrorAction SilentlyContinue
            }
        }
        $global:LASTEXITCODE = $code
        & $global:__nanodock_prompt
    }
}"#;

const BASH_HOOK: &str = r#"# Notifies NanoIsland when a command running >= __NANODOCK_MIN__s finishes.
if [ -z "$__nanodock_hooked" ]; then
    __nanodock_hooked=1
    __nanodock_ready=1
    __nanodock_before() {
        if [ -n "$__nanodock_ready" ] && [ -z "$COMP_LINE" ]; then
            __nanodock_ready=
            __nanodock_start=$SECONDS
            __nanodock_cmd=$BASH_COMMAND
        fi
    }
    __nanodock_after() {
        if [ -n "$__nanodock_start" ]; then
            local seconds=$((SECONDS - __nanodock_start))
            if [ "$seconds" -ge __NANODOCK_MIN__ ]; then
                NANODOCK_COMMAND="$__nanodock_cmd" '__NANODOCK_BRIDGE__' finished --exit "$__nanodock_status" --seconds "$seconds" --shell bash >/dev/null 2>&1
            fi
        fi
        __nanodock_start=
        __nanodock_ready=1
    }
    trap '__nanodock_before' DEBUG
    PROMPT_COMMAND="__nanodock_status=\$?;${PROMPT_COMMAND:+$PROMPT_COMMAND;}__nanodock_after"
fi"#;

/// Supported hook integration target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HookTarget {
    Claude,
    Codex,
    OpenCode,
    PowerShell,
    Bash,
}

impl HookTarget {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "claude" | "claude_code" => Some(Self::Claude),
            "codex" | "codex_cli" => Some(Self::Codex),
            "opencode" => Some(Self::OpenCode),
            "powershell" | "pwsh" => Some(Self::PowerShell),
            "bash" | "gitbash" => Some(Self::Bash),
            _ => None,
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::OpenCode => "OpenCode",
            Self::PowerShell => "PowerShell",
            Self::Bash => "Git Bash",
        }
    }
}

/// Locates `nanodock-bridge.exe` beside the current executable or in `PATH`.
pub fn locate_bridge_executable() -> Option<PathBuf> {
    if let Ok(cur) = std::env::current_exe() {
        if cur
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case(BRIDGE_EXE_NAME))
        {
            return Some(cur);
        }
        if let Some(dir) = cur.parent() {
            let sibling = dir.join(BRIDGE_EXE_NAME);
            if sibling.is_file() {
                return Some(sibling);
            }
        }
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(BRIDGE_EXE_NAME);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn user_home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
}

fn documents_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::System::Com::CoTaskMemFree;
        use windows::Win32::UI::Shell::{FOLDERID_Documents, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

        unsafe {
            if let Ok(raw) = SHGetKnownFolderPath(&FOLDERID_Documents, KF_FLAG_DEFAULT, None) {
                let path = raw.to_string().ok().map(PathBuf::from);
                CoTaskMemFree(Some(raw.0.cast()));
                if let Some(p) = path {
                    return Some(p);
                }
            }
        }
    }
    user_home().map(|h| h.join("Documents"))
}

fn claude_settings_path() -> Option<PathBuf> {
    user_home().map(|h| h.join(".claude").join("settings.json"))
}

fn codex_hooks_path() -> Option<PathBuf> {
    user_home().map(|h| h.join(".codex").join("hooks.json"))
}

fn opencode_plugin_path() -> Option<PathBuf> {
    user_home().map(|h| {
        h.join(".config")
            .join("opencode")
            .join("plugins")
            .join(OPENCODE_PLUGIN_FILE)
    })
}

fn powershell_profile_paths() -> Vec<(PathBuf, bool)> {
    let Some(docs) = documents_dir() else {
        return Vec::new();
    };
    vec![
        (docs.join("PowerShell").join("profile.ps1"), true),
        (docs.join("WindowsPowerShell").join("profile.ps1"), false),
    ]
}

fn bash_profile_path() -> Option<PathBuf> {
    user_home().map(|h| h.join(".bashrc"))
}

/// Inspects current user config files to report which agent and shell hooks are installed.
pub fn detect_hook_install_status(last_message: String) -> AgentHookInstallStatus {
    let file_contains = |path: Option<PathBuf>, needle: &str| {
        path.and_then(|p| std::fs::read_to_string(p).ok())
            .is_some_and(|text| text.contains(needle))
    };
    let ps_installed = powershell_profile_paths().into_iter().any(|(p, _)| {
        std::fs::read_to_string(p)
            .ok()
            .is_some_and(|t| t.contains(SHELL_BEGIN))
    });
    AgentHookInstallStatus {
        bridge_available: locate_bridge_executable().is_some(),
        claude_installed: file_contains(claude_settings_path(), "nanodock-bridge"),
        codex_installed: file_contains(codex_hooks_path(), "nanodock-bridge"),
        opencode_installed: opencode_plugin_path().is_some_and(|p| p.is_file()),
        powershell_installed: ps_installed,
        bash_installed: file_contains(bash_profile_path(), SHELL_BEGIN),
        last_message,
    }
}

/// Installs or uninstalls the hook for `target` using `bridge_exe` (auto-located if `None`).
pub fn toggle_hook_install(
    target: HookTarget,
    enable: bool,
    bridge_exe: Option<&Path>,
) -> Result<String, String> {
    let exe_str = if enable {
        let resolved = match bridge_exe {
            Some(p) => p.to_path_buf(),
            None => locate_bridge_executable()
                .ok_or_else(|| format!("未找到 {BRIDGE_EXE_NAME}，请先构建 nanodock-bridge"))?,
        };
        resolved.to_string_lossy().replace('\\', "/")
    } else {
        String::new()
    };

    match target {
        HookTarget::Claude => {
            let path = claude_settings_path().ok_or("USERPROFILE 未设置")?;
            update_json_hooks(&path, HookTarget::Claude, &exe_str, enable)?;
        }
        HookTarget::Codex => {
            let path = codex_hooks_path().ok_or("USERPROFILE 未设置")?;
            update_json_hooks(&path, HookTarget::Codex, &exe_str, enable)?;
        }
        HookTarget::OpenCode => {
            let path = opencode_plugin_path().ok_or("USERPROFILE 未设置")?;
            if enable {
                let rendered = OPENCODE_PLUGIN_TEMPLATE.replace(
                    "\"__NANODOCK_BRIDGE__\"",
                    &Value::String(exe_str).to_string(),
                );
                write_atomic(&path, &rendered)?;
            } else if path.exists() {
                std::fs::remove_file(&path)
                    .map_err(|e| format!("无法删除 {}: {e}", path.display()))?;
            }
        }
        HookTarget::PowerShell => {
            let block = render_shell_block(HookTarget::PowerShell, &exe_str);
            for (path, may_create) in powershell_profile_paths() {
                update_shell_profile(&path, may_create, &block, enable)?;
            }
        }
        HookTarget::Bash => {
            let path = bash_profile_path().ok_or("USERPROFILE 未设置")?;
            let block = render_shell_block(HookTarget::Bash, &exe_str);
            update_shell_profile(&path, true, &block, enable)?;
        }
    }

    Ok(if enable {
        format!("已接入 {} Hook", target.display_name())
    } else {
        format!("已移除 {} Hook", target.display_name())
    })
}

fn update_json_hooks(
    path: &Path,
    target: HookTarget,
    exe: &str,
    install: bool,
) -> Result<(), String> {
    let original = match std::fs::read_to_string(path) {
        Ok(t) => Some(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("无法读取 {}: {e}", path.display())),
    };
    let mut root: Value = match &original {
        Some(t) if !t.trim().is_empty() => serde_json::from_str(t)
            .map_err(|e| format!("{} 不是有效 JSON: {e}", path.display()))?,
        _ => json!({}),
    };
    let settings = root
        .as_object_mut()
        .ok_or_else(|| format!("{} 根节点不是对象", path.display()))?;

    match target {
        HookTarget::Claude => merge_hooks(
            settings,
            &CLAUDE_EVENTS,
            |extra| {
                let args: Vec<&str> = std::iter::once("claude").chain(extra).collect();
                json!({ "type": "command", "command": exe, "args": args })
            },
            install,
        )?,
        HookTarget::Codex => merge_hooks(
            settings,
            &CODEX_EVENTS,
            |_| {
                let cmd = if exe.contains(' ') {
                    format!("\"{exe}\" codex")
                } else {
                    format!("{exe} codex")
                };
                json!({ "type": "command", "command": cmd })
            },
            install,
        )?,
        _ => {}
    }

    if let Some(text) = original.as_ref().filter(|t| !t.contains("nanodock-bridge")) {
        let backup = path.with_extension("json.nanodock-backup");
        if !backup.exists() {
            let _ = std::fs::write(&backup, text);
        }
    }
    let pretty = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())? + "\n";
    write_atomic(path, &pretty)
}

fn is_our_handler(handler: &Value) -> bool {
    handler
        .get("command")
        .and_then(Value::as_str)
        .is_some_and(|raw| {
            let trimmed = raw.trim();
            let program = match trimmed.strip_prefix('"') {
                Some(rest) => rest.split('"').next().unwrap_or(rest),
                None => trimmed.split_whitespace().next().unwrap_or(trimmed),
            };
            let file = program
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(program)
                .to_ascii_lowercase();
            file == BRIDGE_EXE_NAME || file == "nanodock-bridge"
        })
}

pub(crate) fn merge_hooks(
    settings: &mut Map<String, Value>,
    events: &[HookEventSpec],
    build_handler: impl Fn(Option<&str>) -> Value,
    install: bool,
) -> Result<(), String> {
    let hooks = settings.entry("hooks").or_insert_with(|| json!({}));
    let hooks = hooks
        .as_object_mut()
        .ok_or("\"hooks\" 不是 JSON 对象")?;

    for groups in hooks.values_mut() {
        let Some(groups) = groups.as_array_mut() else {
            continue;
        };
        groups.retain_mut(|group| {
            let Some(handlers) = group.get_mut("hooks").and_then(Value::as_array_mut) else {
                return true;
            };
            let before = handlers.len();
            handlers.retain(|h| !is_our_handler(h));
            !(before > 0 && handlers.is_empty())
        });
    }
    hooks.retain(|_, groups| groups.as_array().is_none_or(|g| !g.is_empty()));

    if install {
        for &(event, matcher, timeout, is_async, extra) in events {
            let mut handler = build_handler(extra);
            if let Some(t) = timeout {
                handler["timeout"] = json!(t);
            }
            if is_async {
                handler["async"] = json!(true);
            }
            let mut group = Map::new();
            if let Some(m) = matcher {
                group.insert("matcher".to_owned(), json!(m));
            }
            group.insert("hooks".to_owned(), json!([handler]));
            let groups = hooks.entry(event).or_insert_with(|| json!([]));
            groups
                .as_array_mut()
                .ok_or_else(|| format!("hooks.{event} 不是数组"))?
                .push(Value::Object(group));
        }
    }
    if hooks.is_empty() {
        settings.remove("hooks");
    }
    Ok(())
}

pub(crate) fn render_shell_block(target: HookTarget, exe: &str) -> String {
    let body = match target {
        HookTarget::PowerShell => POWERSHELL_HOOK.replace("__NANODOCK_BRIDGE__", &exe.replace('\'', "''")),
        HookTarget::Bash => BASH_HOOK.replace("__NANODOCK_BRIDGE__", &exe.replace('\'', r"'\''")),
        _ => String::new(),
    };
    format!(
        "{SHELL_BEGIN}\n{}\n{SHELL_END}\n",
        body.replace("__NANODOCK_MIN__", &LONG_COMMAND_MIN_SECS.to_string())
            .trim_end()
    )
}

pub(crate) fn with_shell_block(text: &str, block: &str) -> String {
    let mut out = without_shell_block(text);
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    if !out.is_empty() {
        out.push('\n');
    }
    out.push_str(block);
    out
}

pub(crate) fn without_shell_block(text: &str) -> String {
    let (Some(start), Some(end)) = (text.find(SHELL_BEGIN), text.find(SHELL_END)) else {
        return text.to_owned();
    };
    if end < start {
        return text.to_owned();
    }
    let mut after = end + SHELL_END.len();
    if text[after..].starts_with("\r\n") {
        after += 2;
    } else if text[after..].starts_with('\n') {
        after += 1;
    }
    let before = text[..start]
        .strip_suffix("\n\n")
        .map(|b| format!("{b}\n"))
        .or_else(|| {
            text[..start]
                .strip_suffix("\r\n\r\n")
                .map(|b| format!("{b}\r\n"))
        })
        .unwrap_or_else(|| text[..start].to_owned());
    format!("{before}{}", &text[after..])
}

fn update_shell_profile(
    path: &Path,
    may_create: bool,
    block: &str,
    install: bool,
) -> Result<(), String> {
    let original = match std::fs::read_to_string(path) {
        Ok(t) => Some(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("无法读取 {}: {e}", path.display())),
    };
    let next = match (&original, install) {
        (None, true) if !may_create => return Ok(()),
        (None, false) => return Ok(()),
        (Some(t), true) => with_shell_block(t, block),
        (None, true) => with_shell_block("", block),
        (Some(t), false) => without_shell_block(t),
    };
    if original.as_deref() == Some(next.as_str()) {
        return Ok(());
    }
    if !install && next.trim().is_empty() {
        let _ = std::fs::remove_file(path);
        return Ok(());
    }
    write_atomic(path, &next)
}

fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("无法创建目录 {}: {e}", dir.display()))?;
    }
    let tmp = path.with_extension("nanodock-tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("无法写入 {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("无法替换 {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_hooks_and_shell_blocks_are_idempotent_and_reversible() {
        let original = json!({
            "model": "sonnet",
            "hooks": {
                "PreToolUse": [{ "matcher": "Bash", "hooks": [{ "type": "command", "command": "my-linter" }] }]
            }
        });
        let mut settings = original.as_object().unwrap().clone();
        merge_hooks(
            &mut settings,
            &CLAUDE_EVENTS,
            |extra| {
                let args: Vec<&str> = std::iter::once("claude").chain(extra).collect();
                json!({ "type": "command", "command": "C:/NanoDock/nanodock-bridge.exe", "args": args })
            },
            true,
        )
        .unwrap();
        assert_eq!(settings["hooks"]["PreToolUse"].as_array().unwrap().len(), 3);
        merge_hooks(&mut settings, &CLAUDE_EVENTS, |_| json!({}), false).unwrap();
        assert_eq!(Value::Object(settings), original);

        let profile = "Set-Alias g git\n";
        let block = render_shell_block(HookTarget::PowerShell, "C:/NanoDock/nanodock-bridge.exe");
        let installed = with_shell_block(profile, &block);
        assert_eq!(without_shell_block(&installed), profile);
    }
}
