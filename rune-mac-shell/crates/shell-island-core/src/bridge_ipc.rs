//! Pure-Rust IPC protocol contracts shared between `nanodock-bridge.exe` (CLI / Agent Hook /
//! Shell Hook bridge) and `shell-app`'s NanoIsland Named Pipe server.
//!
//! Zero Win32 dependencies: line-delimited JSON frames over the current-user-only Named Pipe
//! `\\.\pipe\nanodock-island-bridge-<sanitized-user>`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::sense::LiveActivityKind;

/// Wire protocol version checked on every bridge request.
pub const BRIDGE_PROTOCOL_VERSION: u32 = 1;

/// Maximum incoming payload size accepted from `nanodock-bridge` (4 MiB).
pub const BRIDGE_MAX_PAYLOAD_BYTES: usize = 4 * 1024 * 1024;

/// Coding agent source speaking through `nanodock-bridge`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BridgeAgentSource {
    #[default]
    Claude,
    Codex,
    OpenCode,
}

impl BridgeAgentSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
            Self::OpenCode => "OpenCode",
        }
    }
}

/// Process ancestry & console handle captured by `nanodock-bridge` so NanoIsland can focus
/// the originating terminal or skip notifications when the user is already looking at it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeProcessOrigin {
    /// Ancestor PIDs, nearest first (max 12).
    #[serde(default)]
    pub parents: Vec<u32>,
    /// Visible classic console HWND if any (`0` when none).
    #[serde(default)]
    pub console_hwnd: isize,
}

/// Coding-agent hook event forwarded from `nanodock-bridge` to NanoIsland.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentHookEnvelope {
    pub agent: BridgeAgentSource,
    /// `true` when the hook is blocking and waiting for a decision JSON (e.g. `PermissionRequest`,
    /// `PreToolUse` with `ask`, `Elicitation`, OpenCode `Question`).
    #[serde(default)]
    pub blocking: bool,
    /// Extra mode argument passed to the bridge (e.g. `"ask"` for Claude's blocking `PreToolUse`).
    #[serde(default)]
    pub mode: Option<String>,
    /// Raw hook JSON payload received on `stdin`.
    pub event: Value,
    /// Originating terminal ancestry.
    #[serde(default)]
    pub origin: BridgeProcessOrigin,
}

/// Shell command completion report forwarded by `nanodock-bridge finished`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellFinishedReport {
    pub shell: String,
    pub command: String,
    pub exit_code: i32,
    pub duration_secs: u64,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub origin: BridgeProcessOrigin,
}

/// Phase reported by an external script via `nanodock-bridge activity`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CliActivityPhase {
    #[default]
    Running,
    Done,
    Failed,
}

/// Live activity update sent by `nanodock-bridge activity` (single-shot or `--json` stream).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CliActivityUpdate {
    pub id: String,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub detail: Option<String>,
    #[serde(default)]
    pub progress: Option<f32>,
    #[serde(default)]
    pub phase: CliActivityPhase,
    #[serde(default, rename = "activity_kind")]
    pub kind: Option<LiveActivityKind>,
    /// Optional override for how long a finished activity lingers (ms, clamped to 60 s).
    #[serde(default)]
    pub linger_ms: Option<u64>,
    /// When `true`, prevents automatic stale expiration while running.
    #[serde(default)]
    pub keep: bool,
    /// When `true`, immediately removes the activity with this `id`.
    #[serde(default)]
    pub end: bool,
}

/// Request sent from `nanodock-bridge` to NanoDock's Named Pipe server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BridgeRequest {
    Ping,
    AgentHook(AgentHookEnvelope),
    ShellFinished(ShellFinishedReport),
    LiveActivity(CliActivityUpdate),
}

/// Versioned request envelope serialized as a single JSON line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BridgeFrame {
    pub version: u32,
    pub request: BridgeRequest,
}

/// Response returned from NanoDock's Named Pipe server to `nanodock-bridge`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum BridgeResponse {
    Ack,
    /// Blocking agent hook answered from NanoIsland (`output_json` is printed verbatim to stdout).
    AgentDecision { output_json: String },
    /// Blocking agent hook timed out, dismissed, or handed back to terminal (bridge prints nothing).
    NoDecision,
    /// Protocol or validation rejection (bridge still exits 0 so agents never break).
    Error { message: String },
}

/// Computes the per-user Windows Named Pipe path for `nanodock-bridge`.
pub fn bridge_pipe_name_for_user(username: &str) -> String {
    let mut sanitized = String::with_capacity(username.len().min(48));
    for ch in username.chars().take(48) {
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_') {
            sanitized.push(ch.to_ascii_lowercase());
        } else {
            sanitized.push('_');
        }
    }
    if sanitized.is_empty() {
        sanitized.push_str("default");
    }
    format!(r"\\.\pipe\nanodock-island-bridge-{sanitized}")
}

/// Computes the current user's Named Pipe path from `USERNAME` (with optional `NANODOCK_BRIDGE_PIPE`
/// override for isolated testing).
pub fn default_bridge_pipe_name() -> String {
    if let Ok(custom) = std::env::var("NANODOCK_BRIDGE_PIPE") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return trimmed.to_owned();
        }
    }
    let user = std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_else(|_| "default".to_owned());
    bridge_pipe_name_for_user(&user)
}

/// Sanitizes an activity identifier or source token to `[a-z0-9-_.]` (max `max_len` chars).
pub fn sanitize_bridge_token(raw: &str, max_len: usize) -> Option<String> {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .take(max_len)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    (!cleaned.is_empty()).then_some(cleaned)
}

/// Strips control characters and trims display text from untrusted CLI inputs.
pub fn sanitize_bridge_text(raw: &str, max_chars: usize) -> String {
    raw.chars()
        .filter(|c| !c.is_control() || *c == ' ')
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_activity_request_roundtrips_with_kind_without_tag_collision() {
        let frame = BridgeFrame {
            version: BRIDGE_PROTOCOL_VERSION,
            request: BridgeRequest::LiveActivity(CliActivityUpdate {
                id: "build".into(),
                source: Some("cargo".into()),
                title: Some("Build".into()),
                detail: None,
                progress: Some(0.5),
                phase: CliActivityPhase::Running,
                kind: Some(LiveActivityKind::Build),
                linger_ms: None,
                keep: false,
                end: false,
            }),
        };
        let wire = serde_json::to_string(&frame).expect("serialize");
        let parsed: BridgeFrame = serde_json::from_str(&wire).expect("deserialize");
        assert_eq!(parsed, frame);
    }
}
