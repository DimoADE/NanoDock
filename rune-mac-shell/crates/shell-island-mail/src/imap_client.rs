//! Pure Rust IMAPS (`TcpStream` + `native-tls`) lightweight client with HTTP CONNECT proxy
//! tunneling, `INBOX`-only fetching, `MOVE` trash/restore, and `IDLE` + `DONE` push support.

use std::fmt;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use native_tls::{TlsConnector, TlsStream};
use shell_island_core::MailAccountConfig;

use crate::imap_transport::{classify_io_error, connect_tcp, connect_via_http_proxy};

pub use crate::imap_transport::{
    ProxyConfig, default_trash_mailbox, detect_unsupported_outlook, resolve_host_port,
};

/// Default maximum number of recent inbox messages fetched per sync.
pub const DEFAULT_FETCH_LIMIT: usize = 20;

/// Default socket connect / command timeout for IMAPS operations.
pub const DEFAULT_IMAP_TIMEOUT: Duration = Duration::from_secs(15);

/// Friendly categorized errors emitted by the IMAPS client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImapError {
    OAuthUnsupported(String),
    AuthFailed(String),
    NetworkTimeout(String),
    ProxyError(String),
    MoveUnsupported(String),
    TlsError(String),
    ProtocolError(String),
    IoError(String),
}

impl ImapError {
    /// Returns a concise, user-facing Chinese explanation for UI status surfaces.
    pub fn user_message(&self) -> String {
        match self {
            Self::OAuthUnsupported(msg) => msg.clone(),
            Self::AuthFailed(_) => "邮箱认证失败，请检查账号与 IMAP 授权码 / 应用专用密码".to_owned(),
            Self::NetworkTimeout(_) => "连接邮箱服务器超时，请检查网络或代理设置".to_owned(),
            Self::ProxyError(msg) => format!("HTTP 代理隧道连接失败: {msg}"),
            Self::MoveUnsupported(_) => "当前邮箱服务器不支持 IMAP MOVE，已仅在本地更新状态".to_owned(),
            Self::TlsError(msg) => format!("IMAPS TLS 握手失败: {msg}"),
            Self::ProtocolError(msg) => format!("IMAP 协议错误: {msg}"),
            Self::IoError(msg) => format!("邮箱网络连接异常: {msg}"),
        }
    }
}

impl fmt::Display for ImapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.user_message())
    }
}

impl std::error::Error for ImapError {}

/// Mailbox metadata returned by `SELECT INBOX`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InboxStatus {
    pub exists: u32,
    pub recent: u32,
    pub uid_validity: Option<u32>,
}

/// Raw message payload returned by `FETCH ... (UID FLAGS BODY.PEEK[])`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawImapMessage {
    pub uid: u32,
    pub seen: bool,
    pub raw_rfc822: Vec<u8>,
}

/// Result of a single `IDLE` ... `DONE` wait cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdleEvent {
    NewMail { exists: u32 },
    MailboxChanged,
    Timeout,
    ServerBye,
}

/// Generic IMAP session over any bidirectional byte stream (TLS socket in production or mock stream
/// in unit tests).
pub struct ImapSession<S: Read + Write> {
    reader: BufReader<S>,
    tag_seq: u32,
    capabilities: Vec<String>,
    default_timeout: Duration,
}

/// Production IMAPS client backed by `native_tls::TlsStream<TcpStream>`.
pub type ImapClient = ImapSession<TlsStream<TcpStream>>;

impl ImapClient {
    /// Connects to the account's IMAPS server, optionally tunneling through an HTTP CONNECT proxy.
    pub fn connect(
        account: &MailAccountConfig,
        proxy: Option<&ProxyConfig>,
        timeout: Duration,
    ) -> Result<Self, ImapError> {
        let (host, port) = resolve_host_port(account);
        if let Some(reason) = detect_unsupported_outlook(&host, &account.email) {
            return Err(ImapError::OAuthUnsupported(reason));
        }
        if host.is_empty() {
            return Err(ImapError::ProtocolError("IMAP 服务器地址不能为空".to_owned()));
        }

        let effective_proxy = proxy
            .cloned()
            .or_else(|| account.use_windows_proxy.then(ProxyConfig::from_env).flatten());

        let tcp = match &effective_proxy {
            Some(p) => connect_via_http_proxy(p, &host, port, timeout)?,
            None => connect_tcp(&host, port, timeout)?,
        };
        tcp.set_read_timeout(Some(timeout))
            .map_err(classify_io_error)?;
        tcp.set_write_timeout(Some(timeout))
            .map_err(classify_io_error)?;

        let connector = TlsConnector::new().map_err(|e| ImapError::TlsError(e.to_string()))?;
        let tls = connector
            .connect(&host, tcp)
            .map_err(|e| ImapError::TlsError(e.to_string()))?;

        let mut session = Self::from_stream(tls)?;
        session.default_timeout = timeout;
        Ok(session)
    }

    /// Runs a single RFC 2177 `IDLE` wait bounded by `wait_timeout`, then cleanly sends `DONE`.
    pub fn idle_once(&mut self, wait_timeout: Duration) -> Result<IdleEvent, ImapError> {
        let _ = self
            .reader
            .get_ref()
            .get_ref()
            .set_read_timeout(Some(wait_timeout));
        let res = self.idle_once_on_stream();
        let _ = self
            .reader
            .get_ref()
            .get_ref()
            .set_read_timeout(Some(self.default_timeout));
        res
    }
}

impl<S: Read + Write> ImapSession<S> {
    /// Initializes an IMAP session from an established stream and validates the server greeting.
    pub fn from_stream(stream: S) -> Result<Self, ImapError> {
        let mut session = Self {
            reader: BufReader::new(stream),
            tag_seq: 0,
            capabilities: Vec::new(),
            default_timeout: DEFAULT_IMAP_TIMEOUT,
        };
        let greeting = session.read_line_trimmed()?;
        if !greeting.starts_with("* OK") && !greeting.starts_with("* PREAUTH") {
            return Err(ImapError::ProtocolError(format!(
                "unexpected IMAP greeting: {greeting}"
            )));
        }
        Ok(session)
    }

    /// Consumes the session and returns the underlying stream.
    pub fn into_inner(self) -> S {
        self.reader.into_inner()
    }

    /// Queries and caches server `CAPABILITY` tokens.
    pub fn capability(&mut self) -> Result<Vec<String>, ImapError> {
        let (lines, status) = self.run_simple_command("CAPABILITY")?;
        ensure_ok(&status, "CAPABILITY")?;
        let mut caps = Vec::new();
        for line in lines {
            if let Some(rest) = strip_prefix_ignore_ascii_case(&line, "* CAPABILITY ") {
                caps.extend(rest.split_whitespace().map(|s| s.to_ascii_uppercase()));
            }
        }
        self.capabilities = caps.clone();
        Ok(caps)
    }

    /// Authenticates via IMAP `LOGIN` using the account username and authorization code.
    pub fn login(&mut self, username: &str, password: &str) -> Result<(), ImapError> {
        let user_q = imap_quote(username)?;
        let pass_q = imap_quote(password)?;
        let cmd = format!("LOGIN {user_q} {pass_q}");
        let (_lines, status) = self.run_simple_command(&cmd)?;
        if is_tagged_ok(&status) {
            return Ok(());
        }
        Err(ImapError::AuthFailed(status))
    }

    /// Sends optional RFC 2971 client `ID` metadata (required by NetEase 163/126 before `SELECT`).
    pub fn send_client_id(&mut self) {
        let _ = self.run_simple_command(
            "ID (\"name\" \"NanoDock\" \"version\" \"0.2.6\" \"vendor\" \"NanoDock\")",
        );
    }

    /// Selects `INBOX` exclusively (never touches Junk / Spam / Bulk folders).
    pub fn select_inbox(&mut self) -> Result<InboxStatus, ImapError> {
        let (lines, status) = self.run_simple_command("SELECT INBOX")?;
        ensure_ok(&status, "SELECT INBOX")?;
        let mut info = InboxStatus::default();
        for line in lines {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("* ") {
                let mut parts = rest.split_whitespace();
                if let (Some(num), Some(kind)) = (parts.next(), parts.next())
                    && let Ok(val) = num.parse::<u32>()
                {
                    if kind.eq_ignore_ascii_case("EXISTS") {
                        info.exists = val;
                    } else if kind.eq_ignore_ascii_case("RECENT") {
                        info.recent = val;
                    }
                }
                if let Some(idx) = rest.to_ascii_uppercase().find("UIDVALIDITY ") {
                    let after = &rest[idx + "UIDVALIDITY ".len()..];
                    let digits: String = after.chars().take_while(char::is_ascii_digit).collect();
                    if let Ok(uv) = digits.parse::<u32>() {
                        info.uid_validity = Some(uv);
                    }
                }
            }
        }
        Ok(info)
    }

    /// Fetches up to `limit` (clamped to `1..=60`) most recent messages from `INBOX` using
    /// `BODY.PEEK[]` so server `\Seen` flags are never mutated unexpectedly.
    pub fn fetch_recent_messages(
        &mut self,
        exists: u32,
        limit: usize,
    ) -> Result<Vec<RawImapMessage>, ImapError> {
        if exists == 0 {
            return Ok(Vec::new());
        }
        let count = u32::try_from(limit.clamp(1, 60)).unwrap_or(DEFAULT_FETCH_LIMIT as u32);
        let start = exists.saturating_sub(count.saturating_sub(1)).max(1);
        let tag = self.next_tag();
        self.write_command(
            &tag,
            &format!("FETCH {start}:{exists} (UID FLAGS BODY.PEEK[])"),
        )?;

        let mut messages = Vec::new();
        loop {
            let line = self.read_line_trimmed()?;
            if let Some(status) = strip_tag(&line, &tag) {
                ensure_ok(status, "FETCH")?;
                break;
            }
            if line.starts_with("* ") && line.to_ascii_uppercase().contains(" FETCH ") {
                let msg = self.read_fetch_entry(&line)?;
                messages.push(msg);
            }
        }
        Ok(messages)
    }

    /// Updates the server `\Seen` flag for a single message UID.
    pub fn set_seen(&mut self, uid: u32, seen: bool) -> Result<(), ImapError> {
        let op = if seen { "+FLAGS.SILENT" } else { "-FLAGS.SILENT" };
        let cmd = format!("UID STORE {uid} {op} (\\Seen)");
        let (_lines, status) = self.run_simple_command(&cmd)?;
        ensure_ok(&status, "UID STORE")
    }

    /// Moves a message from `INBOX` into the provider's trash mailbox via RFC 6851 `UID MOVE`.
    pub fn move_to_trash(&mut self, uid: u32, trash_mailbox: &str) -> Result<(), ImapError> {
        let target_q = imap_quote(trash_mailbox)?;
        let cmd = format!("UID MOVE {uid} {target_q}");
        let (_lines, status) = self.run_simple_command(&cmd)?;
        classify_move_status(&status)
    }

    /// Restores a message from the provider's trash mailbox back into `INBOX` via `UID MOVE`.
    pub fn restore_from_trash(&mut self, uid: u32, trash_mailbox: &str) -> Result<(), ImapError> {
        let trash_q = imap_quote(trash_mailbox)?;
        let (_lines, sel_status) = self.run_simple_command(&format!("SELECT {trash_q}"))?;
        ensure_ok(&sel_status, "SELECT trash")?;

        let move_res = {
            let (_lines, status) =
                self.run_simple_command(&format!("UID MOVE {uid} \"INBOX\""))?;
            classify_move_status(&status)
        };
        let _ = self.select_inbox();
        move_res
    }

    /// Runs a single RFC 2177 `IDLE` ... `DONE` cycle directly on the underlying stream.
    pub fn idle_once_on_stream(&mut self) -> Result<IdleEvent, ImapError> {
        let tag = self.next_tag();
        self.write_command(&tag, "IDLE")?;
        let cont = self.read_line_trimmed()?;
        if !cont.starts_with('+') {
            return Err(ImapError::ProtocolError(format!(
                "server rejected IDLE: {cont}"
            )));
        }

        let event = match self.read_line_trimmed() {
            Ok(line) => parse_idle_untagged(&line),
            Err(ImapError::NetworkTimeout(_)) => IdleEvent::Timeout,
            Err(err) => return Err(err),
        };

        self.write_raw("DONE\r\n")?;
        loop {
            let line = self.read_line_trimmed()?;
            if let Some(status) = strip_tag(&line, &tag) {
                ensure_ok(status, "IDLE DONE")?;
                break;
            }
        }
        Ok(event)
    }

    /// Sends a best-effort `LOGOUT` command.
    pub fn logout(&mut self) {
        let _ = self.run_simple_command("LOGOUT");
    }

    pub fn capabilities(&self) -> &[String] {
        &self.capabilities
    }

    fn read_fetch_entry(&mut self, header_line: &str) -> Result<RawImapMessage, ImapError> {
        let mut uid = parse_fetch_uid(header_line);
        let mut seen = parse_fetch_seen(header_line);
        let mut raw_rfc822 = Vec::new();

        if let Some(literal_len) = parse_trailing_literal_len(header_line) {
            raw_rfc822 = vec![0u8; literal_len];
            self.reader
                .read_exact(&mut raw_rfc822)
                .map_err(classify_io_error)?;
            let trailer = self.read_line_trimmed()?;
            if uid == 0 {
                uid = parse_fetch_uid(&trailer);
            }
            if !seen {
                seen = parse_fetch_seen(&trailer);
            }
        }

        Ok(RawImapMessage {
            uid,
            seen,
            raw_rfc822,
        })
    }

    fn run_simple_command(&mut self, command: &str) -> Result<(Vec<String>, String), ImapError> {
        let tag = self.next_tag();
        self.write_command(&tag, command)?;
        let mut untagged = Vec::new();
        loop {
            let line = self.read_line_trimmed()?;
            if let Some(status) = strip_tag(&line, &tag) {
                return Ok((untagged, status.to_owned()));
            }
            untagged.push(line);
        }
    }

    fn next_tag(&mut self) -> String {
        self.tag_seq = self.tag_seq.wrapping_add(1);
        format!("A{:04}", self.tag_seq)
    }

    fn write_command(&mut self, tag: &str, command: &str) -> Result<(), ImapError> {
        self.write_raw(&format!("{tag} {command}\r\n"))
    }

    fn write_raw(&mut self, data: &str) -> Result<(), ImapError> {
        let stream = self.reader.get_mut();
        stream.write_all(data.as_bytes()).map_err(classify_io_error)?;
        stream.flush().map_err(classify_io_error)
    }

    fn read_line_trimmed(&mut self) -> Result<String, ImapError> {
        let mut buf = Vec::new();
        let n = self
            .reader
            .read_until(b'\n', &mut buf)
            .map_err(classify_io_error)?;
        if n == 0 {
            return Err(ImapError::IoError("服务器提前关闭了 IMAP 连接".to_owned()));
        }
        let s = String::from_utf8_lossy(&buf);
        Ok(s.trim_end_matches(['\r', '\n']).to_owned())
    }
}

fn imap_quote(value: &str) -> Result<String, ImapError> {
    if value.contains('\r') || value.contains('\n') {
        return Err(ImapError::ProtocolError("IMAP 参数不能包含换行符".to_owned()));
    }
    let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
    Ok(format!("\"{escaped}\""))
}

fn strip_tag<'a>(line: &'a str, tag: &str) -> Option<&'a str> {
    line.strip_prefix(tag)?.strip_prefix(' ')
}

fn is_tagged_ok(status: &str) -> bool {
    status
        .get(..2)
        .is_some_and(|head| head.eq_ignore_ascii_case("OK"))
}

fn ensure_ok(status: &str, op: &str) -> Result<(), ImapError> {
    if is_tagged_ok(status) {
        Ok(())
    } else {
        Err(ImapError::ProtocolError(format!("{op} 失败: {status}")))
    }
}

fn classify_move_status(status: &str) -> Result<(), ImapError> {
    if is_tagged_ok(status) {
        return Ok(());
    }
    let upper = status.to_ascii_uppercase();
    if upper.contains("BAD")
        || upper.contains("UNKNOWN")
        || upper.contains("UNSUPPORTED")
        || upper.contains("NOT SUPPORTED")
        || upper.contains("MOVE")
    {
        return Err(ImapError::MoveUnsupported(status.to_owned()));
    }
    Err(ImapError::ProtocolError(format!("UID MOVE 失败: {status}")))
}

fn parse_fetch_uid(line: &str) -> u32 {
    let upper = line.to_ascii_uppercase();
    let Some(pos) = upper.find("UID ") else {
        return 0;
    };
    let digits: String = line[pos + 4..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().unwrap_or(0)
}

fn parse_fetch_seen(line: &str) -> bool {
    line.to_ascii_uppercase().contains("\\SEEN")
}

fn parse_trailing_literal_len(line: &str) -> Option<usize> {
    let without_close = line.trim_end().strip_suffix('}')?;
    let (_, digits) = without_close.rsplit_once('{')?;
    digits.parse::<usize>().ok()
}

fn parse_idle_untagged(line: &str) -> IdleEvent {
    let upper = line.to_ascii_uppercase();
    if upper.starts_with("* BYE") {
        return IdleEvent::ServerBye;
    }
    if let Some(rest) = line.strip_prefix("* ") {
        let mut parts = rest.split_whitespace();
        if let (Some(num), Some(kind)) = (parts.next(), parts.next())
            && kind.eq_ignore_ascii_case("EXISTS")
            && let Ok(exists) = num.parse::<u32>()
        {
            return IdleEvent::NewMail { exists };
        }
    }
    IdleEvent::MailboxChanged
}

fn strip_prefix_ignore_ascii_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    if s.get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
    {
        Some(&s[prefix.len()..])
    } else {
        None
    }
}
