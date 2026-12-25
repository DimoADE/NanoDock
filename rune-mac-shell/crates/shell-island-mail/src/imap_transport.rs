//! IMAPS transport helpers: provider presets, Outlook/M365 OAuth rejection, Windows system proxy
//! registry resolution, TCP connection, and HTTP CONNECT proxy tunneling.

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use base64::Engine as _;
use shell_island_core::{MailAccountConfig, MailProviderKind};

use crate::imap_client::ImapError;

/// `HKCU` registry subkey storing Windows Internet Settings proxy configuration.
pub const WINDOWS_INTERNET_SETTINGS_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";

/// User-facing Chinese explanation returned whenever an Outlook / Microsoft 365 account is
/// configured with static IMAP password login.
pub const OUTLOOK_OAUTH_UNSUPPORTED_MSG: &str =
    "Outlook/Microsoft 365 需 OAuth2 授权，当前 IMAP 密码直连已被微软禁用，请改用支持 IMAP 授权码/应用专用密码的邮箱。";

/// Optional HTTP CONNECT proxy configuration (from Windows registry, environment variables, or
/// explicit override).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyConfig {
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
}

impl ProxyConfig {
    /// Parses `http://[user:pass@]host:port`, `https://...`, or `host:port` into a
    /// [`ProxyConfig`]. Rejects non-HTTP proxy schemes (such as `socks5://`) and invalid ports.
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }

        let without_scheme = if let Some((scheme, rest)) = trimmed.split_once("://") {
            if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
                return None;
            }
            rest
        } else {
            trimmed
        };
        let without_trailing_slash = without_scheme.trim_end_matches('/');
        if without_trailing_slash.is_empty() {
            return None;
        }

        let (auth, host_port) = match without_trailing_slash.rsplit_once('@') {
            Some((a, hp)) => (Some(a), hp),
            None => (None, without_trailing_slash),
        };
        if host_port.contains('/') || host_port.contains('?') || host_port.contains('#') {
            return None;
        }

        let (host, port_str) = host_port.rsplit_once(':')?;
        let port: u16 = port_str.parse().ok()?;
        if port == 0 {
            return None;
        }
        let host = host.trim().trim_matches(['[', ']']);
        if host.is_empty() || host.chars().any(char::is_whitespace) {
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

    /// Parses a Windows `ProxyServer` registry value, supporting both single-endpoint strings
    /// (`127.0.0.1:7890`) and multi-protocol semicolon-separated lists
    /// (`http=127.0.0.1:7890;https=127.0.0.1:7891;socks=127.0.0.1:7892`).
    ///
    /// For multi-protocol lists, `https=` is preferred over `http=` because IMAPS tunnels over
    /// HTTP `CONNECT`. Pure `socks=` entries without an HTTP/HTTPS proxy return `None`.
    pub fn parse_windows_proxy_server(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }

        if is_multi_protocol_proxy_string(trimmed) {
            let mut https_candidate: Option<Self> = None;
            let mut http_candidate: Option<Self> = None;
            for entry in trimmed.split(';') {
                let entry = entry.trim();
                let Some((proto, target)) = entry.split_once('=') else {
                    continue;
                };
                let proto = proto.trim();
                if proto.eq_ignore_ascii_case("https") {
                    if https_candidate.is_none() {
                        https_candidate = Self::parse(target);
                    }
                } else if proto.eq_ignore_ascii_case("http") && http_candidate.is_none() {
                    http_candidate = Self::parse(target);
                }
            }
            return https_candidate.or(http_candidate);
        }

        Self::parse(trimmed)
    }

    /// Reads the active Windows manual HTTP proxy from
    /// `HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings` when `ProxyEnable != 0`.
    #[cfg(windows)]
    pub fn from_windows_registry() -> Option<Self> {
        let key = windows_registry::CURRENT_USER
            .open(WINDOWS_INTERNET_SETTINGS_KEY)
            .ok()?;
        let enabled = key.get_u32("ProxyEnable").ok().unwrap_or(0);
        if enabled == 0 {
            return None;
        }
        let server = key.get_string("ProxyServer").ok()?;
        Self::parse_windows_proxy_server(&server)
    }

    /// Non-Windows stub returning `None`.
    #[cfg(not(windows))]
    pub fn from_windows_registry() -> Option<Self> {
        None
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

    /// Resolves the Windows registry system proxy first (when `ProxyEnable != 0`), falling back to
    /// `HTTPS_PROXY` / `HTTP_PROXY` environment variables when the registry proxy is disabled.
    pub fn from_windows_or_env() -> Option<Self> {
        Self::from_windows_registry().or_else(Self::from_env)
    }
}

fn is_multi_protocol_proxy_string(raw: &str) -> bool {
    raw.split(';').any(|entry| {
        let Some((proto, _)) = entry.trim().split_once('=') else {
            return false;
        };
        let p = proto.trim();
        !p.is_empty()
            && !p.contains("://")
            && !p.contains('@')
            && p.bytes().all(|b| b.is_ascii_alphanumeric())
    })
}

/// Detects Outlook / Hotmail / Live / Microsoft 365 hosts or addresses that require OAuth2 and
/// returns a clear Chinese explanation.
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
        Some(OUTLOOK_OAUTH_UNSUPPORTED_MSG.to_owned())
    } else {
        None
    }
}

/// Checks whether a [`MailAccountConfig`] targets Outlook / Hotmail / Live / Microsoft 365
/// (either via [`MailProviderKind::Outlook`] or by host/email heuristic).
pub fn detect_unsupported_outlook_account(account: &MailAccountConfig) -> Option<String> {
    if account.provider.requires_oauth2() {
        return Some(OUTLOOK_OAUTH_UNSUPPORTED_MSG.to_owned());
    }
    let (host, _) = resolve_host_port(account);
    detect_unsupported_outlook(&host, &account.email)
}

/// Returns `true` when the provider requires an RFC 2971 `ID` handshake (NetEase 163 / 126).
pub const fn needs_pre_login_id(provider: MailProviderKind) -> bool {
    matches!(
        provider,
        MailProviderKind::NetEase163 | MailProviderKind::NetEase126
    )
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
        MailProviderKind::Outlook => "Deleted",
        MailProviderKind::CustomImap => "Trash",
    }
}

pub(crate) fn validate_proxy_target_host(target_host: &str) -> Result<(), ImapError> {
    let trimmed = target_host.trim();
    if trimmed.is_empty()
        || trimmed
            .bytes()
            .any(|b| b == b'\r' || b == b'\n' || b == 0 || b.is_ascii_whitespace())
    {
        return Err(ImapError::ProxyError(
            "目标主机名包含非法控制字符或空白".to_owned(),
        ));
    }
    Ok(())
}

pub(crate) fn connect_tcp(host: &str, port: u16, timeout: Duration) -> Result<TcpStream, ImapError> {
    let addrs: Vec<_> = (host, port)
        .to_socket_addrs()
        .map_err(classify_io_error)?
        .collect();
    if addrs.is_empty() {
        return Err(ImapError::IoError(format!("无法解析服务器地址 {host}:{port}")));
    }
    let mut last_err = None;
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, timeout) {
            Ok(stream) => return Ok(stream),
            Err(err) => last_err = Some(err),
        }
    }
    Err(last_err.map_or_else(
        || ImapError::IoError(format!("无法连接到 {host}:{port}")),
        classify_io_error,
    ))
}

pub(crate) fn connect_via_http_proxy(
    proxy: &ProxyConfig,
    target_host: &str,
    target_port: u16,
    timeout: Duration,
) -> Result<TcpStream, ImapError> {
    validate_proxy_target_host(target_host)?;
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

    let mut header_bytes = Vec::with_capacity(256);
    let mut peek_buf = [0u8; 1024];
    while header_bytes.len() < 8_192 {
        let peeked = stream
            .peek(&mut peek_buf)
            .map_err(|e| ImapError::ProxyError(e.to_string()))?;
        if peeked == 0 {
            return Err(ImapError::ProxyError("代理提前关闭连接".to_owned()));
        }
        let max_take = (8_192 - header_bytes.len()).min(peeked);
        // Find `\r\n\r\n` boundary across the existing tail + peeked chunk without consuming
        // any bytes belonging to the subsequent TLS handshake.
        let tail_start = header_bytes.len().saturating_sub(3);
        let mut combined = Vec::with_capacity((header_bytes.len() - tail_start) + max_take);
        combined.extend_from_slice(&header_bytes[tail_start..]);
        combined.extend_from_slice(&peek_buf[..max_take]);
        let end_in_peek = combined
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .map(|pos| pos + 4 - (header_bytes.len() - tail_start));
        let consume_len = end_in_peek.unwrap_or(max_take);
        let mut discard = [0u8; 1024];
        stream
            .read_exact(&mut discard[..consume_len])
            .map_err(|e| ImapError::ProxyError(e.to_string()))?;
        header_bytes.extend_from_slice(&discard[..consume_len]);
        if header_bytes.ends_with(b"\r\n\r\n") {
            let resp = String::from_utf8_lossy(&header_bytes);
            let status_line = resp.lines().next().unwrap_or_default();
            match parse_http_status_code(status_line) {
                Some(200..=299) => return Ok(stream),
                Some(100 | 102..=199) => {
                    header_bytes.clear();
                    continue;
                }
                Some(407) => {
                    return Err(ImapError::ProxyError(
                        "Windows 系统代理需要认证 (407)".to_owned(),
                    ));
                }
                _ => {
                    return Err(ImapError::ProxyError(format!(
                        "代理拒绝隧道请求: {status_line}"
                    )));
                }
            }
        }
    }
    Err(ImapError::ProxyError("代理响应头过长".to_owned()))
}

fn parse_http_status_code(status_line: &str) -> Option<u16> {
    let mut fields = status_line.split_whitespace();
    let version = fields.next()?;
    if !version.eq_ignore_ascii_case("HTTP/1.0") && !version.eq_ignore_ascii_case("HTTP/1.1") {
        return None;
    }
    let code = fields.next()?;
    if code.len() == 3 && code.bytes().all(|b| b.is_ascii_digit()) {
        code.parse::<u16>().ok()
    } else {
        None
    }
}

pub(crate) fn classify_io_error(err: std::io::Error) -> ImapError {
    match err.kind() {
        ErrorKind::TimedOut | ErrorKind::WouldBlock => ImapError::NetworkTimeout(err.to_string()),
        _ => ImapError::IoError(err.to_string()),
    }
}
