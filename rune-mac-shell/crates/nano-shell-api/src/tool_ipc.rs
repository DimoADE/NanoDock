//! Pure Layer 2 out-of-process tool isolation contract for Phase 3 (`nanodock-tools.exe`).
//!
//! Defines strongly-typed tool identifiers ([`OutOfProcessToolKind`]), CLI argument & named-pipe
//! single-instance wake wire serialization ([`ToolLaunchRequest`]), and the shell launch/fallback
//! policy ([`OutOfProcessMode`]) without introducing any Win32 or `unsafe` dependency.

/// Environment variable overriding out-of-process tool launching (`1`/`0`/`auto`).
pub const OUT_OF_PROCESS_TOOLS_ENV: &str = "NANODOCK_OUT_OF_PROCESS_TOOLS";

/// Sibling multi-tool executable name colocated next to `nanodock-app.exe` / `shell-app.exe`.
pub const NANODOCK_TOOLS_EXE_NAME: &str = "nanodock-tools.exe";

/// Maximum accepted single-line IPC message length (bytes) over the tool activation named pipe.
pub const TOOL_IPC_MAX_LINE_BYTES: usize = 16 * 1024;

/// Standalone on-demand tools eligible for out-of-process lifecycle & crash isolation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OutOfProcessToolKind {
    Files,
    Archive,
    Sysmon,
    AppMgr,
    Search,
    Shot,
}

impl OutOfProcessToolKind {
    /// Ordered list of all six isolated tool kinds.
    pub const ALL: [Self; 6] = [
        Self::Files,
        Self::Archive,
        Self::Sysmon,
        Self::AppMgr,
        Self::Search,
        Self::Shot,
    ];

    /// Canonical `--tool=<name>` value used in CLI invocations and named-pipe names.
    #[must_use]
    pub const fn as_cli_name(self) -> &'static str {
        match self {
            Self::Files => "files",
            Self::Archive => "archive",
            Self::Sysmon => "sysmon",
            Self::AppMgr => "appmgr",
            Self::Search => "search",
            Self::Shot => "shot",
        }
    }

    /// Parses a canonical `--tool` token or common alias (case-insensitive).
    #[must_use]
    pub fn parse_cli_name(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "files" | "nanofiles" => Some(Self::Files),
            "archive" | "nanoarchive" => Some(Self::Archive),
            "sysmon" | "monitor" | "nanomonitor" => Some(Self::Sysmon),
            "appmgr" | "app-manager" | "app_manager" | "nanoappmanager" => Some(Self::AppMgr),
            "search" | "nanosearch" => Some(Self::Search),
            "shot" | "capture" | "nanoshot" => Some(Self::Shot),
            _ => None,
        }
    }

    /// Returns the deterministic Windows named-pipe endpoint used to focus/reuse a running tool
    /// instance within the same user session.
    #[must_use]
    pub fn pipe_name(self, session_tag: &str) -> String {
        let sanitized: String = session_tag
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .take(48)
            .collect();
        let suffix = if sanitized.is_empty() {
            "default"
        } else {
            sanitized.as_str()
        };
        format!(r"\\.\pipe\nanodock-tool-{}-{suffix}", self.as_cli_name())
    }
}

/// Shell policy governing whether a standalone tool launches inside `nanodock-tools.exe` or falls
/// back in-process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutOfProcessMode {
    /// Use `nanodock-tools.exe` automatically when present alongside the shell executable; fall
    /// back seamlessly to the in-process feature crate when absent.
    Auto,
    /// Prefer `nanodock-tools.exe` whenever present (same graceful fallback if missing).
    ForceOutOfProcess,
    /// Disable out-of-process spawning and always open tools in-process.
    ForceInProcess,
}

impl OutOfProcessMode {
    /// Parses [`OUT_OF_PROCESS_TOOLS_ENV`] (`0`/`false`/`off`/`inproc` disables; `1`/`true`/`on`
    /// forces; unset/empty/`auto` selects [`Self::Auto`]).
    #[must_use]
    pub fn parse_env_value(raw: Option<&str>) -> Self {
        let Some(val) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
            return Self::Auto;
        };
        match val.to_ascii_lowercase().as_str() {
            "0" | "false" | "off" | "no" | "inproc" | "in-process" => Self::ForceInProcess,
            "1" | "true" | "on" | "yes" | "outproc" | "out-of-process" => {
                Self::ForceOutOfProcess
            }
            _ => Self::Auto,
        }
    }

    /// Pure policy deciding whether the shell should dispatch to `nanodock-tools.exe`.
    ///
    /// Headless snapshot/verification runs always stay in-process for deterministic rendering.
    #[must_use]
    pub const fn should_spawn_external(
        self,
        tools_exe_exists: bool,
        is_headless: bool,
    ) -> bool {
        if is_headless || !tools_exe_exists {
            return false;
        }
        !matches!(self, Self::ForceInProcess)
    }
}

/// Structured launch & activation payload shared between the resident shell and
/// `nanodock-tools.exe` (both via CLI arguments on cold launch and via single-line IPC when
/// focusing an already running tool process).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolLaunchRequest {
    pub tool: OutOfProcessToolKind,
    pub parent_pid: Option<u32>,
    pub session_tag: Option<String>,
    pub initial_path: Option<String>,
    pub tab_index: Option<usize>,
    pub query: Option<String>,
    pub shot_action: Option<String>,
    pub dark_theme: Option<bool>,
    pub reduce_transparency: Option<bool>,
    pub locale: Option<String>,
}

impl ToolLaunchRequest {
    /// Creates a minimal launch request targeting `tool`.
    #[must_use]
    pub fn new(tool: OutOfProcessToolKind) -> Self {
        Self {
            tool,
            parent_pid: None,
            session_tag: None,
            initial_path: None,
            tab_index: None,
            query: None,
            shot_action: None,
            dark_theme: None,
            reduce_transparency: None,
            locale: None,
        }
    }

    /// Serializes this request into CLI arguments suitable for spawning `nanodock-tools.exe`.
    #[must_use]
    pub fn to_cli_args(&self) -> Vec<String> {
        let mut args = vec![format!("--tool={}", self.tool.as_cli_name())];
        if let Some(pid) = self.parent_pid {
            args.push(format!("--parent-pid={pid}"));
        }
        if let Some(ref tag) = self.session_tag
            && !tag.is_empty()
        {
            args.push(format!("--session={tag}"));
        }
        if let Some(ref path) = self.initial_path
            && !path.is_empty()
        {
            args.push(format!("--path={path}"));
        }
        if let Some(tab) = self.tab_index {
            args.push(format!("--tab={tab}"));
        }
        if let Some(ref query) = self.query
            && !query.is_empty()
        {
            args.push(format!("--query={query}"));
        }
        if let Some(ref action) = self.shot_action
            && !action.is_empty()
        {
            args.push(format!("--shot-action={action}"));
        }
        if let Some(dark) = self.dark_theme {
            args.push(format!("--theme={}", if dark { "dark" } else { "light" }));
        }
        if let Some(rt) = self.reduce_transparency {
            args.push(format!(
                "--reduce-transparency={}",
                if rt { "1" } else { "0" }
            ));
        }
        if let Some(ref loc) = self.locale
            && !loc.is_empty()
        {
            args.push(format!("--locale={loc}"));
        }
        args
    }

    /// Parses CLI arguments (excluding argv\[0\]) back into a [`ToolLaunchRequest`].
    pub fn from_cli_args<I, S>(args: I) -> Result<Self, String>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut iter = args
            .into_iter()
            .map(|s| s.as_ref().to_string())
            .collect::<Vec<_>>()
            .into_iter()
            .peekable();
        let mut tool: Option<OutOfProcessToolKind> = None;
        let mut req = Self::new(OutOfProcessToolKind::Files);

        while let Some(arg) = iter.next() {
            let (flag, inline_val) = match arg.split_once('=') {
                Some((k, v)) => (k, Some(v.to_string())),
                None => (arg.as_str(), None),
            };
            let next_val = |inline: Option<String>,
                            it: &mut std::iter::Peekable<std::vec::IntoIter<String>>|
             -> Result<String, String> {
                match inline {
                    Some(v) => Ok(v),
                    None => it
                        .next()
                        .ok_or_else(|| format!("missing value for argument `{flag}`")),
                }
            };
            match flag {
                "--tool" => {
                    let raw = next_val(inline_val, &mut iter)?;
                    tool = Some(
                        OutOfProcessToolKind::parse_cli_name(&raw)
                            .ok_or_else(|| format!("unknown --tool value `{raw}`"))?,
                    );
                }
                "--parent-pid" => {
                    let raw = next_val(inline_val, &mut iter)?;
                    req.parent_pid = Some(
                        raw.parse::<u32>()
                            .map_err(|_| format!("invalid --parent-pid `{raw}`"))?,
                    );
                }
                "--session" => req.session_tag = Some(next_val(inline_val, &mut iter)?),
                "--path" => req.initial_path = Some(next_val(inline_val, &mut iter)?),
                "--tab" => {
                    let raw = next_val(inline_val, &mut iter)?;
                    req.tab_index = Some(
                        raw.parse::<usize>()
                            .map_err(|_| format!("invalid --tab `{raw}`"))?,
                    );
                }
                "--query" => req.query = Some(next_val(inline_val, &mut iter)?),
                "--shot-action" => req.shot_action = Some(next_val(inline_val, &mut iter)?),
                "--theme" => {
                    let raw = next_val(inline_val, &mut iter)?;
                    req.dark_theme = match raw.to_ascii_lowercase().as_str() {
                        "dark" | "1" | "true" => Some(true),
                        "light" | "0" | "false" => Some(false),
                        _ => return Err(format!("invalid --theme `{raw}`")),
                    };
                }
                "--reduce-transparency" => {
                    let raw = next_val(inline_val, &mut iter)?;
                    req.reduce_transparency = match raw.to_ascii_lowercase().as_str() {
                        "1" | "true" | "on" => Some(true),
                        "0" | "false" | "off" => Some(false),
                        _ => return Err(format!("invalid --reduce-transparency `{raw}`")),
                    };
                }
                "--locale" => req.locale = Some(next_val(inline_val, &mut iter)?),
                other => return Err(format!("unrecognized argument `{other}`")),
            }
        }

        let Some(kind) = tool else {
            return Err("missing required `--tool=<kind>` argument".to_string());
        };
        req.tool = kind;
        Ok(req)
    }

    /// Encodes this request as a single newline-free percent-escaped wire line for named-pipe
    /// single-instance activation.
    #[must_use]
    pub fn encode_ipc_line(&self) -> String {
        let mut fields = vec![format!("tool={}", self.tool.as_cli_name())];
        if let Some(pid) = self.parent_pid {
            fields.push(format!("parent_pid={pid}"));
        }
        if let Some(ref tag) = self.session_tag {
            fields.push(format!("session={}", escape_wire_value(tag)));
        }
        if let Some(ref path) = self.initial_path {
            fields.push(format!("path={}", escape_wire_value(path)));
        }
        if let Some(tab) = self.tab_index {
            fields.push(format!("tab={tab}"));
        }
        if let Some(ref query) = self.query {
            fields.push(format!("query={}", escape_wire_value(query)));
        }
        if let Some(ref action) = self.shot_action {
            fields.push(format!("shot_action={}", escape_wire_value(action)));
        }
        if let Some(dark) = self.dark_theme {
            fields.push(format!("dark={}", u8::from(dark)));
        }
        if let Some(rt) = self.reduce_transparency {
            fields.push(format!("rt={}", u8::from(rt)));
        }
        if let Some(ref loc) = self.locale {
            fields.push(format!("locale={}", escape_wire_value(loc)));
        }
        fields.join("&")
    }

    /// Decodes a single wire line produced by [`Self::encode_ipc_line`].
    pub fn decode_ipc_line(line: &str) -> Result<Self, String> {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.len() > TOOL_IPC_MAX_LINE_BYTES {
            return Err("invalid IPC line length".to_string());
        }
        let mut tool: Option<OutOfProcessToolKind> = None;
        let mut req = Self::new(OutOfProcessToolKind::Files);
        for pair in trimmed.split('&') {
            let (k, raw_v) = pair
                .split_once('=')
                .ok_or_else(|| format!("malformed IPC token `{pair}`"))?;
            let v = unescape_wire_value(raw_v)?;
            match k {
                "tool" => {
                    tool = Some(
                        OutOfProcessToolKind::parse_cli_name(&v)
                            .ok_or_else(|| format!("unknown IPC tool `{v}`"))?,
                    );
                }
                "parent_pid" => {
                    req.parent_pid = Some(
                        v.parse::<u32>()
                            .map_err(|_| format!("invalid IPC parent_pid `{v}`"))?,
                    );
                }
                "session" => req.session_tag = Some(v),
                "path" => req.initial_path = Some(v),
                "tab" => {
                    req.tab_index = Some(
                        v.parse::<usize>()
                            .map_err(|_| format!("invalid IPC tab `{v}`"))?,
                    );
                }
                "query" => req.query = Some(v),
                "shot_action" => req.shot_action = Some(v),
                "dark" => req.dark_theme = Some(v == "1"),
                "rt" => req.reduce_transparency = Some(v == "1"),
                "locale" => req.locale = Some(v),
                _ => {}
            }
        }
        let Some(kind) = tool else {
            return Err("missing `tool` in IPC payload".to_string());
        };
        req.tool = kind;
        Ok(req)
    }
}

fn escape_wire_value(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        let safe = byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'_' | b'.' | b':' | b'/' | b'\\');
        if safe {
            out.push(byte as char);
        } else {
            use std::fmt::Write;
            let _ = write!(&mut out, "%{byte:02X}");
        }
    }
    out
}

fn unescape_wire_value(encoded: &str) -> Result<String, String> {
    let bytes = encoded.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err("truncated percent escape in IPC payload".to_string());
            }
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3])
                .map_err(|_| "non-UTF8 hex escape".to_string())?;
            let val = u8::from_str_radix(hex, 16)
                .map_err(|_| format!("invalid hex escape `%{hex}`"))?;
            out.push(val);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "IPC payload value is not valid UTF-8".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_kind_round_trips_cli_names_aliases_and_pipes() {
        for kind in OutOfProcessToolKind::ALL {
            assert_eq!(
                OutOfProcessToolKind::parse_cli_name(kind.as_cli_name()),
                Some(kind)
            );
            assert!(kind.pipe_name("u123").starts_with(r"\\.\pipe\nanodock-tool-"));
        }
        assert_eq!(
            OutOfProcessToolKind::parse_cli_name("NanoMonitor"),
            Some(OutOfProcessToolKind::Sysmon)
        );
        assert_eq!(
            OutOfProcessToolKind::parse_cli_name("app-manager"),
            Some(OutOfProcessToolKind::AppMgr)
        );
        assert_eq!(
            OutOfProcessToolKind::parse_cli_name("capture"),
            Some(OutOfProcessToolKind::Shot)
        );
        assert_eq!(
            OutOfProcessToolKind::Files.pipe_name("bad/name:*?123"),
            r"\\.\pipe\nanodock-tool-files-badname123"
        );
    }

    #[test]
    fn cli_and_ipc_round_trip_unicode_paths_and_special_chars() {
        let mut req = ToolLaunchRequest::new(OutOfProcessToolKind::Files);
        req.parent_pid = Some(4242);
        req.session_tag = Some("sess-1".into());
        req.initial_path = Some(r"C:\Users\测试 用户\A&B=C%20\Downloads".into());
        req.tab_index = Some(2);
        req.query = Some("hello & world = 100%".into());
        req.shot_action = Some("region".into());
        req.dark_theme = Some(true);
        req.reduce_transparency = Some(false);
        req.locale = Some("zh-CN".into());

        let cli = req.to_cli_args();
        let parsed_cli = ToolLaunchRequest::from_cli_args(&cli).expect("parse cli");
        assert_eq!(parsed_cli, req);

        let wire = req.encode_ipc_line();
        assert!(!wire.contains('\n') && !wire.contains('\r'));
        let parsed_wire = ToolLaunchRequest::decode_ipc_line(&wire).expect("parse wire");
        assert_eq!(parsed_wire, req);
    }

    #[test]
    fn out_of_process_mode_respects_env_exe_presence_and_headless_guard() {
        assert_eq!(OutOfProcessMode::parse_env_value(None), OutOfProcessMode::Auto);
        assert_eq!(
            OutOfProcessMode::parse_env_value(Some("0")),
            OutOfProcessMode::ForceInProcess
        );
        assert_eq!(
            OutOfProcessMode::parse_env_value(Some("1")),
            OutOfProcessMode::ForceOutOfProcess
        );
        assert!(OutOfProcessMode::Auto.should_spawn_external(true, false));
        assert!(!OutOfProcessMode::Auto.should_spawn_external(false, false));
        assert!(!OutOfProcessMode::Auto.should_spawn_external(true, true));
        assert!(!OutOfProcessMode::ForceInProcess.should_spawn_external(true, false));
    }
}
