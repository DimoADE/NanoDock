//! Process row, priority, access level, and process-tree structures.

use serde::{Deserialize, Serialize};

/// Effective access level available for inspecting/controlling a process under current privileges.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProcessAccessLevel {
    Full,
    #[default]
    Limited,
    Restricted,
}

/// Windows process scheduling priority class.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProcessPriority {
    Idle,
    BelowNormal,
    #[default]
    Normal,
    AboveNormal,
    High,
    Realtime,
    Unknown,
}

impl ProcessPriority {
    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::BelowNormal => "Below Normal",
            Self::Normal => "Normal",
            Self::AboveNormal => "Above Normal",
            Self::High => "High",
            Self::Realtime => "Realtime",
            Self::Unknown => "Unknown",
        }
    }
}

/// Live differential snapshot row for a single OS process.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProcessRow {
    pub pid: u32,
    pub parent_pid: u32,
    pub name: String,
    pub exe_path: Option<String>,
    pub command_line: Option<String>,
    pub creation_time_100ns: u64,
    pub cpu_percent: f32,
    pub cpu_single_core_spike: bool,
    pub working_set_bytes: u64,
    pub private_bytes: u64,
    pub io_read_bytes_per_sec: u64,
    pub io_write_bytes_per_sec: u64,
    pub io_read_total_bytes: u64,
    pub io_write_total_bytes: u64,
    pub thread_count: u32,
    pub handle_count: u32,
    pub session_id: u32,
    pub priority: ProcessPriority,
    pub is_eco_qos: bool,
    pub is_elevated: Option<bool>,
    pub is_protected: bool,
    pub access_level: ProcessAccessLevel,
    pub governor_badge: Option<String>,
    pub gpu_percent: f32,
    pub gpu_vram_bytes: u64,
    pub gpu_engine: String,
    pub net_recv_bps: u64,
    pub net_sent_bps: u64,
    pub io_priority: String,
    pub app_group_name: String,
}

/// Flattened hierarchy node referencing an index into `SystemSnapshot::processes`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessTreeNode {
    pub pid: u32,
    pub parent_pid: u32,
    pub depth: u16,
    pub row_index: usize,
    pub child_indices: Vec<usize>,
    pub descendant_pids: Vec<u32>,
}

/// Derives a friendly application group name for grouping multi-process apps
/// (e.g. `chrome.exe` -> `"Google Chrome"`, `Code.exe` / `rust-analyzer.exe` -> `"Visual Studio Code"`).
pub fn derive_app_group_name(exe_name: &str, exe_path: Option<&str>) -> String {
    let base = exe_name
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(exe_name)
        .trim();
    let lower = base.to_ascii_lowercase();

    if let Some(known) = match_known_exe_group(&lower) {
        return known.to_string();
    }
    if let Some(path) = exe_path
        && let Some(by_path) = match_known_path_group(path)
    {
        return by_path.to_string();
    }
    friendly_name_from_exe(base)
}

fn match_known_exe_group(lower_exe: &str) -> Option<&'static str> {
    match lower_exe {
        "chrome.exe" | "chrome_proxy.exe" | "googleupdate.exe" | "crashpad_handler.exe" => {
            Some("Google Chrome")
        }
        "msedge.exe" | "msedgewebview2.exe" | "elevation_service.exe" => Some("Microsoft Edge"),
        "code.exe"
        | "code - insiders.exe"
        | "rust-analyzer.exe"
        | "rust-analyzer-proc-macro-srv.exe" => Some("Visual Studio Code"),
        "firefox.exe" | "plugin-container.exe" => Some("Firefox"),
        "shell-app.exe" | "nanodock.exe" => Some("NanoDock"),
        "explorer.exe" => Some("Windows Explorer"),
        "svchost.exe" => Some("Windows Services"),
        "windowsterminal.exe" | "openconsole.exe" | "conhost.exe" => Some("Windows Terminal"),
        "discord.exe" => Some("Discord"),
        "slack.exe" => Some("Slack"),
        "wechat.exe" | "wechatappex.exe" | "wechatplayer.exe" => Some("WeChat"),
        "qq.exe" | "qqmusic.exe" => Some("QQ"),
        "steam.exe" | "steamwebhelper.exe" | "steamservice.exe" => Some("Steam"),
        "spotify.exe" => Some("Spotify"),
        "docker.exe" | "docker desktop.exe" | "com.docker.backend.exe" => Some("Docker Desktop"),
        "powershell.exe" | "pwsh.exe" => Some("PowerShell"),
        "cmd.exe" => Some("Command Prompt"),
        "cargo.exe" | "rustc.exe" | "rustdoc.exe" | "clippy-driver.exe" => Some("Rust Toolchain"),
        "devenv.exe" | "msbuild.exe" => Some("Visual Studio"),
        "notion.exe" => Some("Notion"),
        "obsidian.exe" => Some("Obsidian"),
        "telegram.exe" => Some("Telegram"),
        _ => None,
    }
}

fn match_known_path_group(exe_path: &str) -> Option<&'static str> {
    let lower = exe_path.to_ascii_lowercase();
    if lower.contains("\\microsoft vs code\\") || lower.contains("/microsoft vs code/") {
        return Some("Visual Studio Code");
    }
    if lower.contains("\\google\\chrome\\") || lower.contains("/google/chrome/") {
        return Some("Google Chrome");
    }
    if lower.contains("\\microsoft\\edge\\") || lower.contains("/microsoft/edge/") {
        return Some("Microsoft Edge");
    }
    if lower.contains("\\mozilla firefox\\") || lower.contains("/mozilla firefox/") {
        return Some("Firefox");
    }
    if lower.contains("\\discord\\") || lower.contains("/discord/") {
        return Some("Discord");
    }
    if lower.contains("\\slack\\") || lower.contains("/slack/") {
        return Some("Slack");
    }
    if lower.contains("\\steam\\") || lower.contains("/steam/") {
        return Some("Steam");
    }
    None
}

fn friendly_name_from_exe(base: &str) -> String {
    if base.is_empty() {
        return String::new();
    }
    let stem = base
        .len()
        .checked_sub(4)
        .filter(|&cut| cut > 0 && base.is_char_boundary(cut))
        .and_then(|cut| {
            base.get(cut..)
                .filter(|ext| ext.eq_ignore_ascii_case(".exe"))
                .map(|_| &base[..cut])
        })
        .unwrap_or(base);
    let mut out = String::with_capacity(stem.len());
    let mut cap_next = true;
    for ch in stem.chars() {
        if ch == '_' || ch == '-' {
            if !out.ends_with(' ') && !out.is_empty() {
                out.push(' ');
            }
            cap_next = true;
        } else if cap_next {
            for upper in ch.to_uppercase() {
                out.push(upper);
            }
            cap_next = false;
        } else {
            out.push(ch);
        }
    }
    if out.is_empty() {
        base.to_string()
    } else {
        out
    }
}
