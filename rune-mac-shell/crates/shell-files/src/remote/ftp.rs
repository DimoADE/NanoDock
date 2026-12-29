//! Pure-Rust RFC 959 FTP & explicit FTPS (`AUTH TLS`) client.
//!
//! Security guarantees:
//! - Plaintext FTP is rejected for non-loopback hosts unless `allow_insecure_plaintext` is set.
//! - Passive mode only (`EPSV`, fallback `PASV`); server-advertised IPv4 addresses in `PASV`
//!   replies are **deliberately ignored** and data sockets always dial the original control peer IP
//!   to prevent FTP bounce / SSRF attacks.
//! - Command arguments are checked against CR/LF/NUL injection before transmission.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

use encoding_rs::GBK;
use native_tls::{TlsConnector, TlsStream};
use time::{Date, Month, OffsetDateTime, PrimitiveDateTime, Time};

use crate::model::{FileEntry, RemoteConnectionProfile, RemoteProtocol, RemoteUri};

use super::RemoteFilesystem;
use super::store::{RemoteCredentialStore, ensure_transport_security, remote_file_entry};

const FTP_TIMEOUT_SECS: u64 = 15;
const MAX_LISTING_BYTES: usize = 8 * 1024 * 1024;

/// Pure-Rust FTP / explicit FTPS client implementing [`RemoteFilesystem`].
#[derive(Debug, Clone)]
pub struct FtpClient {
    timeout: Duration,
}

impl Default for FtpClient {
    fn default() -> Self {
        Self::new()
    }
}

impl FtpClient {
    /// Creates an FTP/FTPS client with the default 15-second I/O timeout.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            timeout: Duration::from_secs(FTP_TIMEOUT_SECS),
        }
    }

    /// Creates an FTP/FTPS client with a custom socket timeout.
    #[must_use]
    pub const fn with_timeout(timeout: Duration) -> Self {
        Self { timeout }
    }

    fn connect(
        &self,
        profile: &RemoteConnectionProfile,
        credentials: &dyn RemoteCredentialStore,
    ) -> io::Result<FtpSession> {
        let use_tls = profile.protocol == RemoteProtocol::Ftps;
        ensure_transport_security(profile, use_tls)?;

        let port = if profile.port == 0 {
            profile.protocol.default_port()
        } else {
            profile.port
        };
        let addr = (profile.host.as_str(), port)
            .to_socket_addrs()?
            .next()
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::AddrNotAvailable,
                    format!("could not resolve FTP host '{}:{}'", profile.host, port),
                )
            })?;
        let tcp = TcpStream::connect_timeout(&addr, self.timeout)?;
        tcp.set_read_timeout(Some(self.timeout))?;
        tcp.set_write_timeout(Some(self.timeout))?;
        let peer_ip = tcp.peer_addr()?.ip();

        let mut session = FtpSession {
            stream: Some(FtpStream::Plain(BufReader::new(tcp))),
            peer_ip,
            host: profile.host.clone(),
            use_tls,
            timeout: self.timeout,
        };

        let greeting = session.read_reply()?;
        expect_code(&greeting, &[220], "FTP greeting")?;

        if use_tls {
            let reply = session.command("AUTH TLS")?;
            expect_code(&reply, &[234], "AUTH TLS")?;
            session.upgrade_control_tls()?;
            let pbsz = session.command("PBSZ 0")?;
            expect_code(&pbsz, &[200], "PBSZ 0")?;
            let prot = session.command("PROT P")?;
            expect_code(&prot, &[200], "PROT P")?;
        }

        let user = if profile.username.is_empty() {
            "anonymous"
        } else {
            profile.username.as_str()
        };
        let secret = credentials.load_secret(&profile.id)?;
        let pass = secret.as_ref().map_or("anonymous@", |s| s.as_str());

        let user_reply = session.command_with_arg("USER", user)?;
        if user_reply.code == 331 {
            let pass_reply = session.command_with_arg("PASS", pass)?;
            expect_code(&pass_reply, &[230, 202], "PASS")?;
        } else {
            expect_code(&user_reply, &[230, 202], "USER")?;
        }

        let _ = session.command("OPTS UTF8 ON");
        let type_reply = session.command("TYPE I")?;
        expect_code(&type_reply, &[200], "TYPE I")?;

        Ok(session)
    }
}

impl RemoteFilesystem for FtpClient {
    fn protocol(&self) -> RemoteProtocol {
        RemoteProtocol::Ftp
    }

    fn list_dir(
        &self,
        uri: &RemoteUri,
        profile: &RemoteConnectionProfile,
        credentials: &dyn RemoteCredentialStore,
    ) -> io::Result<Vec<FileEntry>> {
        let mut session = self.connect(profile, credentials)?;
        let cwd = session.command_with_arg("CWD", &uri.path)?;
        expect_code(&cwd, &[250], "CWD")?;

        let entries = match session.transfer_read("MLSD", MAX_LISTING_BYTES) {
            Ok(raw) => parse_mlsd_listing(&raw, uri),
            Err(_) => {
                let raw = session.transfer_read("LIST", MAX_LISTING_BYTES)?;
                parse_list_listing(&raw, uri)
            }
        };
        let _ = session.command("QUIT");
        Ok(entries)
    }

    fn read_bytes(
        &self,
        uri: &RemoteUri,
        profile: &RemoteConnectionProfile,
        credentials: &dyn RemoteCredentialStore,
        max_bytes: usize,
    ) -> io::Result<Vec<u8>> {
        let mut session = self.connect(profile, credentials)?;
        sanitize_ftp_arg(&uri.path)?;
        let cmd = format!("RETR {}", uri.path);
        let data = session.transfer_read(&cmd, max_bytes)?;
        let _ = session.command("QUIT");
        Ok(data)
    }

    fn write_bytes(
        &self,
        uri: &RemoteUri,
        profile: &RemoteConnectionProfile,
        credentials: &dyn RemoteCredentialStore,
        data: &[u8],
    ) -> io::Result<()> {
        let mut session = self.connect(profile, credentials)?;
        sanitize_ftp_arg(&uri.path)?;
        let cmd = format!("STOR {}", uri.path);
        session.transfer_write(&cmd, data)?;
        let _ = session.command("QUIT");
        Ok(())
    }

    fn create_dir(
        &self,
        uri: &RemoteUri,
        profile: &RemoteConnectionProfile,
        credentials: &dyn RemoteCredentialStore,
    ) -> io::Result<()> {
        let mut session = self.connect(profile, credentials)?;
        let reply = session.command_with_arg("MKD", &uri.path)?;
        expect_code(&reply, &[257, 250], "MKD")?;
        let _ = session.command("QUIT");
        Ok(())
    }

    fn remove(
        &self,
        uri: &RemoteUri,
        is_dir: bool,
        profile: &RemoteConnectionProfile,
        credentials: &dyn RemoteCredentialStore,
    ) -> io::Result<()> {
        let mut session = self.connect(profile, credentials)?;
        let verb = if is_dir { "RMD" } else { "DELE" };
        let reply = session.command_with_arg(verb, &uri.path)?;
        expect_code(&reply, &[250], verb)?;
        let _ = session.command("QUIT");
        Ok(())
    }

    fn rename(
        &self,
        from: &RemoteUri,
        to: &RemoteUri,
        profile: &RemoteConnectionProfile,
        credentials: &dyn RemoteCredentialStore,
    ) -> io::Result<()> {
        let mut session = self.connect(profile, credentials)?;
        let rnfr = session.command_with_arg("RNFR", &from.path)?;
        expect_code(&rnfr, &[350], "RNFR")?;
        let rnto = session.command_with_arg("RNTO", &to.path)?;
        expect_code(&rnto, &[250], "RNTO")?;
        let _ = session.command("QUIT");
        Ok(())
    }
}

enum FtpStream {
    Plain(BufReader<TcpStream>),
    Tls(Box<BufReader<TlsStream<TcpStream>>>),
}

struct FtpReply {
    code: u16,
    text: String,
}

struct FtpSession {
    stream: Option<FtpStream>,
    peer_ip: IpAddr,
    host: String,
    use_tls: bool,
    timeout: Duration,
}

impl FtpSession {
    fn upgrade_control_tls(&mut self) -> io::Result<()> {
        let current = self
            .stream
            .take()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "FTP stream missing"))?;
        let tcp = match current {
            FtpStream::Plain(reader) => reader.into_inner(),
            FtpStream::Tls(reader) => {
                self.stream = Some(FtpStream::Tls(reader));
                return Ok(());
            }
        };
        let connector = TlsConnector::new()
            .map_err(|e| io::Error::other(format!("TLS connector init failed: {e}")))?;
        let tls = connector
            .connect(&self.host, tcp)
            .map_err(|e| io::Error::other(format!("FTPS control TLS handshake failed: {e}")))?;
        self.stream = Some(FtpStream::Tls(Box::new(BufReader::new(tls))));
        Ok(())
    }

    fn send_line(&mut self, line: &str) -> io::Result<()> {
        let wire = format!("{line}\r\n");
        let stream = self
            .stream
            .as_mut()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "FTP stream closed"))?;
        match stream {
            FtpStream::Plain(reader) => {
                reader.get_mut().write_all(wire.as_bytes())?;
                reader.get_mut().flush()
            }
            FtpStream::Tls(reader) => {
                reader.get_mut().write_all(wire.as_bytes())?;
                reader.get_mut().flush()
            }
        }
    }

    fn read_line(&mut self) -> io::Result<String> {
        let mut buf = Vec::new();
        let stream = self
            .stream
            .as_mut()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotConnected, "FTP stream closed"))?;
        let n = match stream {
            FtpStream::Plain(reader) => reader.read_until(b'\n', &mut buf)?,
            FtpStream::Tls(reader) => reader.read_until(b'\n', &mut buf)?,
        };
        if n == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "FTP control connection closed unexpectedly",
            ));
        }
        Ok(decode_ftp_bytes(&buf))
    }

    fn read_reply(&mut self) -> io::Result<FtpReply> {
        let first = self.read_line()?;
        let code = parse_reply_code(&first).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("malformed FTP reply: {}", first.trim()),
            )
        })?;
        let mut lines = vec![first.trim_end_matches(['\r', '\n']).to_owned()];
        if first.as_bytes().get(3) == Some(&b'-') {
            let end_prefix = format!("{code:03} ");
            loop {
                let next = self.read_line()?;
                let trimmed = next.trim_end_matches(['\r', '\n']).to_owned();
                let done = trimmed.starts_with(&end_prefix);
                lines.push(trimmed);
                if done {
                    break;
                }
            }
        }
        Ok(FtpReply {
            code,
            text: lines.join("\n"),
        })
    }

    fn command(&mut self, cmd: &str) -> io::Result<FtpReply> {
        self.send_line(cmd)?;
        self.read_reply()
    }

    fn command_with_arg(&mut self, verb: &str, arg: &str) -> io::Result<FtpReply> {
        sanitize_ftp_arg(arg)?;
        self.command(&format!("{verb} {arg}"))
    }

    fn open_passive_data_stream(&mut self) -> io::Result<DataStream> {
        let port = match self.command("EPSV") {
            Ok(reply) if reply.code == 229 => parse_epsv_port(&reply.text),
            _ => None,
        };
        let port = match port {
            Some(p) => p,
            None => {
                let pasv = self.command("PASV")?;
                expect_code(&pasv, &[227], "PASV")?;
                parse_pasv_port_ignoring_ip(&pasv.text).ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("invalid PASV reply: {}", pasv.text),
                    )
                })?
            }
        };
        let data_addr = resolve_passive_data_addr(self.peer_ip, port);
        let tcp = TcpStream::connect_timeout(&data_addr, self.timeout)?;
        tcp.set_read_timeout(Some(self.timeout))?;
        tcp.set_write_timeout(Some(self.timeout))?;
        if self.use_tls {
            let connector = TlsConnector::new()
                .map_err(|e| io::Error::other(format!("FTPS data TLS init failed: {e}")))?;
            let tls = connector
                .connect(&self.host, tcp)
                .map_err(|e| io::Error::other(format!("FTPS data TLS handshake failed: {e}")))?;
            Ok(DataStream::Tls(Box::new(tls)))
        } else {
            Ok(DataStream::Plain(tcp))
        }
    }

    fn transfer_read(&mut self, command: &str, max_bytes: usize) -> io::Result<Vec<u8>> {
        let mut data_stream = self.open_passive_data_stream()?;
        let pre = self.command(command)?;
        expect_code(&pre, &[125, 150], command)?;

        let mut out = Vec::new();
        let limit = max_bytes.saturating_add(1) as u64;
        (&mut data_stream).take(limit).read_to_end(&mut out)?;
        drop(data_stream);

        let done = self.read_reply()?;
        expect_code(&done, &[226, 250], command)?;
        if out.len() > max_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("FTP transfer exceeded safety cap of {max_bytes} bytes"),
            ));
        }
        Ok(out)
    }

    fn transfer_write(&mut self, command: &str, payload: &[u8]) -> io::Result<()> {
        let mut data_stream = self.open_passive_data_stream()?;
        let pre = self.command(command)?;
        expect_code(&pre, &[125, 150], command)?;

        data_stream.write_all(payload)?;
        data_stream.flush()?;
        drop(data_stream);

        let done = self.read_reply()?;
        expect_code(&done, &[226, 250], command)?;
        Ok(())
    }
}

enum DataStream {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

impl Read for DataStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.read(buf),
            Self::Tls(s) => s.read(buf),
        }
    }
}

impl Write for DataStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.write(buf),
            Self::Tls(s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(s) => s.flush(),
            Self::Tls(s) => s.flush(),
        }
    }
}

fn sanitize_ftp_arg(arg: &str) -> io::Result<()> {
    if arg.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "FTP argument contains forbidden control character",
        ));
    }
    Ok(())
}

fn parse_reply_code(line: &str) -> Option<u16> {
    let prefix = line.get(..3)?;
    if prefix.bytes().all(|b| b.is_ascii_digit()) {
        prefix.parse::<u16>().ok()
    } else {
        None
    }
}

fn expect_code(reply: &FtpReply, allowed: &[u16], context: &str) -> io::Result<()> {
    if allowed.contains(&reply.code) {
        return Ok(());
    }
    let kind = match reply.code {
        530 => io::ErrorKind::PermissionDenied,
        550 => io::ErrorKind::NotFound,
        _ => io::ErrorKind::Other,
    };
    Err(io::Error::new(
        kind,
        format!("FTP {context} failed ({}): {}", reply.code, reply.text),
    ))
}

/// Parses an RFC 2428 `EPSV` reply (`229 Entering Extended Passive Mode (|||port|)`).
#[must_use]
pub fn parse_epsv_port(reply: &str) -> Option<u16> {
    let open = reply.find('(')?;
    let close = reply[open + 1..].find(')')? + open + 1;
    let inner = &reply[open + 1..close];
    let mut chars = inner.chars();
    let delim = chars.next()?;
    let parts: Vec<&str> = inner.split(delim).collect();
    if parts.len() < 4 {
        return None;
    }
    let port = parts[3].trim().parse::<u16>().ok()?;
    (port > 0).then_some(port)
}

/// Parses an RFC 959 `PASV` reply `(h1,h2,h3,h4,p1,p2)` and **deliberately ignores `h1..h4`**,
/// returning only the data port `p1 * 256 + p2`.
#[must_use]
pub fn parse_pasv_port_ignoring_ip(reply: &str) -> Option<u16> {
    let open = reply.find('(')?;
    let close = reply[open + 1..].find(')')? + open + 1;
    let nums: Vec<u8> = reply[open + 1..close]
        .split(',')
        .map(|s| s.trim().parse::<u8>().ok())
        .collect::<Option<Vec<_>>>()?;
    if nums.len() != 6 {
        return None;
    }
    let port = (u16::from(nums[4]) << 8) | u16::from(nums[5]);
    (port > 0).then_some(port)
}

/// Combines the original control socket peer IP with a passive data port so server-advertised IPs
/// can never hijack the data connection (anti-bounce defense).
#[must_use]
pub const fn resolve_passive_data_addr(control_peer_ip: IpAddr, port: u16) -> SocketAddr {
    SocketAddr::new(control_peer_ip, port)
}

/// Decodes FTP listing or reply bytes as UTF-8, falling back to GBK for legacy CJK servers.
#[must_use]
pub fn decode_ftp_bytes(raw: &[u8]) -> String {
    match std::str::from_utf8(raw) {
        Ok(valid) => valid.to_owned(),
        Err(_) => GBK.decode(raw).0.into_owned(),
    }
}

/// Parses an RFC 3659 `MLSD` machine-readable directory listing into [`FileEntry`] records.
#[must_use]
pub fn parse_mlsd_listing(raw: &[u8], base_uri: &RemoteUri) -> Vec<FileEntry> {
    let text = decode_ftp_bytes(raw);
    let mut entries = Vec::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        let Some((facts_raw, name_raw)) = line.split_once(' ') else {
            continue;
        };
        let name = name_raw.trim();
        if name.is_empty() || name == "." || name == ".." {
            continue;
        }
        let mut is_dir = false;
        let mut skip_special = false;
        let mut size_bytes: Option<u64> = None;
        let mut modified_unix_secs: i64 = 0;

        for fact in facts_raw.split(';').filter(|f| !f.is_empty()) {
            let Some((key, val)) = fact.split_once('=') else {
                continue;
            };
            if key.eq_ignore_ascii_case("type") {
                if val.eq_ignore_ascii_case("cdir") || val.eq_ignore_ascii_case("pdir") {
                    skip_special = true;
                } else if val.eq_ignore_ascii_case("dir") {
                    is_dir = true;
                }
            } else if key.eq_ignore_ascii_case("size") {
                size_bytes = val.parse::<u64>().ok();
            } else if key.eq_ignore_ascii_case("modify")
                && let Some(ts) = parse_mlsd_timestamp(val)
            {
                modified_unix_secs = ts;
            }
        }
        if skip_special {
            continue;
        }
        entries.push(remote_file_entry(
            base_uri,
            name.to_owned(),
            is_dir,
            if is_dir { None } else { size_bytes },
            modified_unix_secs,
        ));
    }
    entries
}

/// Parses Unix (`drwxr-xr-x ...`) and DOS/IIS (`MM-DD-YY HH:MMAM <DIR> name`) `LIST` output.
#[must_use]
pub fn parse_list_listing(raw: &[u8], base_uri: &RemoteUri) -> Vec<FileEntry> {
    let text = decode_ftp_bytes(raw);
    let mut entries = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed
                .get(..6)
                .is_some_and(|p| p.eq_ignore_ascii_case("total "))
        {
            continue;
        }
        if let Some(entry) = parse_unix_list_line(trimmed, base_uri)
            .or_else(|| parse_dos_list_line(trimmed, base_uri))
        {
            entries.push(entry);
        }
    }
    entries
}

pub(crate) fn parse_unix_list_line(line: &str, base_uri: &RemoteUri) -> Option<FileEntry> {
    let first = line.as_bytes().first().copied()?;
    if !matches!(first, b'-' | b'd' | b'l') || line.len() < 12 {
        return None;
    }
    let is_dir = first == b'd';
    let mut parts = line.split_whitespace();
    let _perms = parts.next()?;
    let _links = parts.next()?;
    let _owner = parts.next()?;
    let _group = parts.next()?;
    let size_token = parts.next()?;
    let month_token = parts.next()?;
    let day_token = parts.next()?;
    let year_or_time = parts.next()?;

    let size_bytes = if is_dir {
        None
    } else {
        size_token.parse::<u64>().ok()
    };
    let name_rest = extract_tail_after_nth_field(line, 8)?;
    let name = if first == b'l' {
        name_rest
            .split_once(" -> ")
            .map_or(name_rest, |(left, _)| left)
            .trim()
    } else {
        name_rest.trim()
    };
    if name.is_empty() || name == "." || name == ".." {
        return None;
    }
    let modified = parse_unix_list_date(month_token, day_token, year_or_time).unwrap_or(0);
    Some(remote_file_entry(
        base_uri,
        name.to_owned(),
        is_dir,
        size_bytes,
        modified,
    ))
}

fn parse_dos_list_line(line: &str, base_uri: &RemoteUri) -> Option<FileEntry> {
    let mut parts = line.split_whitespace();
    let date_tok = parts.next()?;
    let time_tok = parts.next()?;
    let size_or_dir = parts.next()?;
    let date_parts: Vec<&str> = date_tok.split('-').collect();
    if date_parts.len() != 3 {
        return None;
    }
    let month = date_parts[0].parse::<u8>().ok()?;
    let day = date_parts[1].parse::<u8>().ok()?;
    let mut year = date_parts[2].parse::<i32>().ok()?;
    if year < 100 {
        year += if year >= 70 { 1900 } else { 2000 };
    }
    let is_dir = size_or_dir.eq_ignore_ascii_case("<DIR>");
    let size_bytes = if is_dir {
        None
    } else {
        Some(size_or_dir.parse::<u64>().ok()?)
    };
    let name = extract_tail_after_nth_field(line, 3)?.trim();
    if name.is_empty() || name == "." || name == ".." {
        return None;
    }
    let modified = parse_dos_timestamp(year, month, day, time_tok).unwrap_or(0);
    Some(remote_file_entry(
        base_uri,
        name.to_owned(),
        is_dir,
        size_bytes,
        modified,
    ))
}

fn extract_tail_after_nth_field(line: &str, fields: usize) -> Option<&str> {
    let bytes = line.as_bytes();
    let mut idx = 0usize;
    let mut seen = 0usize;
    while idx < bytes.len() && seen < fields {
        while idx < bytes.len() && bytes[idx].is_ascii_whitespace() {
            idx += 1;
        }
        if idx >= bytes.len() {
            return None;
        }
        while idx < bytes.len() && !bytes[idx].is_ascii_whitespace() {
            idx += 1;
        }
        seen += 1;
    }
    while idx < bytes.len() && bytes[idx].is_ascii_whitespace() {
        idx += 1;
    }
    line.get(idx..)
}

fn parse_mlsd_timestamp(val: &str) -> Option<i64> {
    let core = val.split('.').next()?;
    if core.len() < 14 {
        return None;
    }
    let year: i32 = core.get(0..4)?.parse().ok()?;
    let month_u8: u8 = core.get(4..6)?.parse().ok()?;
    let day: u8 = core.get(6..8)?.parse().ok()?;
    let hour: u8 = core.get(8..10)?.parse().ok()?;
    let min: u8 = core.get(10..12)?.parse().ok()?;
    let sec: u8 = core.get(12..14)?.parse().ok()?;
    let month = Month::try_from(month_u8).ok()?;
    let date = Date::from_calendar_date(year, month, day).ok()?;
    let time = Time::from_hms(hour, min, sec).ok()?;
    Some(PrimitiveDateTime::new(date, time).assume_utc().unix_timestamp())
}

fn parse_unix_list_date(month_str: &str, day_str: &str, year_or_time: &str) -> Option<i64> {
    let month = match month_str.to_ascii_lowercase().as_str() {
        "jan" => Month::January,
        "feb" => Month::February,
        "mar" => Month::March,
        "apr" => Month::April,
        "may" => Month::May,
        "jun" => Month::June,
        "jul" => Month::July,
        "aug" => Month::August,
        "sep" => Month::September,
        "oct" => Month::October,
        "nov" => Month::November,
        "dec" => Month::December,
        _ => return None,
    };
    let day: u8 = day_str.parse().ok()?;
    let (year, hour, min) = if let Some((h, m)) = year_or_time.split_once(':') {
        let now_year = OffsetDateTime::now_utc().year();
        (now_year, h.parse::<u8>().ok()?, m.parse::<u8>().ok()?)
    } else {
        (year_or_time.parse::<i32>().ok()?, 0, 0)
    };
    let date = Date::from_calendar_date(year, month, day).ok()?;
    let time = Time::from_hms(hour, min, 0).ok()?;
    Some(PrimitiveDateTime::new(date, time).assume_utc().unix_timestamp())
}

fn parse_dos_timestamp(year: i32, month_u8: u8, day: u8, time_tok: &str) -> Option<i64> {
    let upper = time_tok.to_ascii_uppercase();
    let (core, is_pm, is_12h) = if let Some(s) = upper.strip_suffix("PM") {
        (s, true, true)
    } else if let Some(s) = upper.strip_suffix("AM") {
        (s, false, true)
    } else {
        (upper.as_str(), false, false)
    };
    let (h_str, m_str) = core.split_once(':')?;
    let mut hour: u8 = h_str.parse().ok()?;
    let min: u8 = m_str.parse().ok()?;
    if is_12h {
        if is_pm && hour < 12 {
            hour += 12;
        } else if !is_pm && hour == 12 {
            hour = 0;
        }
    }
    let month = Month::try_from(month_u8).ok()?;
    let date = Date::from_calendar_date(year, month, day).ok()?;
    let time = Time::from_hms(hour, min, 0).ok()?;
    Some(PrimitiveDateTime::new(date, time).assume_utc().unix_timestamp())
}
