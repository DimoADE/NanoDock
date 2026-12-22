//! IMAPS transport helpers: provider presets, Outlook/M365 OAuth rejection, TCP connection, and
//! optional HTTP CONNECT proxy tunneling.

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use base64::Engine as _;
use shell_island_core::{MailAccountConfig, MailProviderKind};

use crate::imap_client::ImapError;

/// Optional manual HTTP CONNECT proxy configuration (primarily for on-demand Gmail tunneling).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyConfig {
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
}

impl ProxyConfig {
    /// Parses `http://[user:pass@]host:port` or `host:port` into a [`ProxyConfig`].
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        let without_scheme = trimmed
            .strip_prefix("http://")
            .or_else(|| trimmed.strip_prefix("https://"))
            .unwrap_or(trimmed)
            .trim_end_matches('/');

        let (auth, host_port) = match without_scheme.rsplit_once('@') {
            Some((a, hp)) => (Some(a), hp),
            None => (None, without_scheme),
        };
        let (host, port_str) = host_port.rsplit_once(':')?;
        let port: u16 = port_str.parse().ok()?;
        let host = host.trim().trim_matches(['[', ']']);
        if host.is_empty() {
            return None;
        }
        let (username, password) = match auth {
            Some(cred) => match cred.split_once(':') {
                Some((u, p)) => (Some(u.to_owned()), Some(p.to_owned())),
                None => (Some(cred.to_owned()), None),
            },
            None => (None, None),
        };
        Some(Self {
            host: host.to_owned(),
            port,
            username,
            password,
        })
    }

    /// Reads a proxy endpoint from standard environment variables (`HTTPS_PROXY` / `HTTP_PROXY`).
    pub fn from_env() -> Option<Self> {
        for var in ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"] {
            if let Ok(val) = std::env::var(var)
                && let Some(cfg) = Self::parse(&val)
            {
                return Some(cfg);
            }
        }
        None
    }
}

/// Detects Outlook / Hotmail / Live / Microsoft 365 hosts or addresses that require OAuth2 and
/// returns a clear unsupported explanation.
pub fn detect_unsupported_outlook(host: &str, email: &str) -> Option<String> {
    let h = host.trim().to_ascii_lowercase();
    let domain = email
        .trim()
        .rsplit_once('@')
        .map_or("", |(_, d)| d)
        .to_ascii_lowercase();

    let host_blocked = h == "outlook.office365.com"
        || h == "imap-mail.outlook.com"
        || h == "outlook.live.com"
        || h == "imap.outlook.com"
        || h.ends_with(".office365.com")
        || h.ends_with(".outlook.com")
        || h.ends_with(".hotmail.com")
        || h.ends_with(".live.com");

    let domain_blocked = domain.starts_with("outlook.")
        || domain.starts_with("hotmail.")
        || domain.starts_with("live.")
        || domain == "msn.com"
        || domain.ends_with(".onmicrosoft.com")
        || domain == "office365.com";

    if host_blocked || domain_blocked {
        Some(
            "Outlook / Hotmail / Live / Microsoft 365 要求 OAuth2 认证，当前版本暂不支持，请改用支持 IMAP 授权码/应用专用密码的邮箱。"
                .to_owned(),
        )
    } else {
        None
    }
}

/// Resolves the effective IMAP `(host, port)` from an account config, falling back to provider
/// presets when `imap_host` is blank.
pub fn resolve_host_port(account: &MailAccountConfig) -> (String, u16) {
    let (preset_host, preset_port) = account.provider.default_host_port();
    let host = if account.imap_host.trim().is_empty() {
        preset_host.to_owned()
    } else {
        account.imap_host.trim().to_owned()
    };
    let port = if account.imap_port == 0 {
        preset_port
    } else {
        account.imap_port
    };
    (host, port)
}

/// Default trash folder name per built-in mail provider.
pub const fn default_trash_mailbox(provider: MailProviderKind) -> &'static str {
    match provider {
        MailProviderKind::Gmail => "[Gmail]/Trash",
        MailProviderKind::Qq
        | MailProviderKind::NetEase163
        | MailProviderKind::NetEase126
        | MailProviderKind::TencentExmail
        | MailProviderKind::ICloud => "Deleted Messages",
        MailProviderKind::CustomImap => "Trash",
    }
}

pub(crate) fn connect_tcp(host: &str, port: u16, timeout: Duration) -> Result<TcpStream, ImapError> {
    let addr = (host, port)
        .to_socket_addrs()
        .map_err(classify_io_error)?
        .next()
        .ok_or_else(|| ImapError::IoError(format!("无法解析服务器地址 {host}:{port}")))?;
    TcpStream::connect_timeout(&addr, timeout).map_err(classify_io_error)
}

pub(crate) fn connect_via_http_proxy(
    proxy: &ProxyConfig,
    target_host: &str,
    target_port: u16,
    timeout: Duration,
) -> Result<TcpStream, ImapError> {
    let mut stream = connect_tcp(&proxy.host, proxy.port, timeout)
        .map_err(|e| ImapError::ProxyError(e.user_message()))?;
    stream
        .set_read_timeout(Some(timeout))
        .map_err(classify_io_error)?;
    stream
        .set_write_timeout(Some(timeout))
        .map_err(classify_io_error)?;

    let mut req = format!(
        "CONNECT {target_host}:{target_port} HTTP/1.1\r\nHost: {target_host}:{target_port}\r\nProxy-Connection: Keep-Alive\r\n"
    );
    if let Some(user) = &proxy.username {
        let pass = proxy.password.as_deref().unwrap_or("");
        let token = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{pass}"));
        req.push_str(&format!("Proxy-Authorization: Basic {token}\r\n"));
    }
    req.push_str("\r\n");
    stream
        .write_all(req.as_bytes())
        .map_err(|e| ImapError::ProxyError(e.to_string()))?;
    stream
        .flush()
        .map_err(|e| ImapError::ProxyError(e.to_string()))?;

    let mut header_bytes = Vec::new();
    let mut byte = [0u8; 1];
    while header_bytes.len() < 8_192 {
        let n = stream
            .read(&mut byte)
            .map_err(|e| ImapError::ProxyError(e.to_string()))?;
        if n == 0 {
            return Err(ImapError::ProxyError("代理提前关闭连接".to_owned()));
        }
        header_bytes.push(byte[0]);
        if header_bytes.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    let resp = String::from_utf8_lossy(&header_bytes);
    let status_line = resp.lines().next().unwrap_or_default();
    if !status_line.contains(" 200") {
        return Err(ImapError::ProxyError(format!(
            "代理拒绝隧道请求: {status_line}"
        )));
    }
    Ok(stream)
}

pub(crate) fn classify_io_error(err: std::io::Error) -> ImapError {
    match err.kind() {
        ErrorKind::TimedOut | ErrorKind::WouldBlock => ImapError::NetworkTimeout(err.to_string()),
        _ => ImapError::IoError(err.to_string()),
    }
}
