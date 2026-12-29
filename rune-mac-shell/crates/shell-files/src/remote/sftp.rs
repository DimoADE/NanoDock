//! SFTP client and OpenSSH `known_hosts` host-key fingerprint verifier.
//!
//! Isolation & security strategy:
//! - Strictly validates hosts, usernames, and remote paths against leading-dash option injection
//!   and control characters before invoking system OpenSSH `sftp.exe` directly (zero `cmd.exe`
//!   shell invocation, `CREATE_NO_WINDOW`, `BatchMode=yes`, `StrictHostKeyChecking=yes`).
//! - Provides a pure-Rust `KnownHostsStore` for verifying `SHA256:...` host fingerprints and
//!   matching expected fingerprints configured on [`RemoteConnectionProfile::host_fingerprint`].

use std::fs;
use std::io::{self, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::model::{FileEntry, RemoteConnectionProfile, RemoteProtocol, RemoteUri};

use super::RemoteFilesystem;
use super::ftp::parse_unix_list_line;
use super::store::RemoteCredentialStore;

const CREATE_NO_WINDOW_FLAG: u32 = 0x0800_0000;
static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Single parsed host entry from a `known_hosts` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownHostEntry {
    pub host_pattern: String,
    pub key_type: String,
    pub key_material: String,
}

/// Outcome of verifying a remote SSH server's host fingerprint against trusted records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostKeyDecision {
    Trusted,
    Unknown,
    Mismatch { expected: String, actual: String },
}

/// Pure-Rust OpenSSH `known_hosts` store supporting host:port patterns and `SHA256:` verification.
#[derive(Debug, Clone, Default)]
pub struct KnownHostsStore {
    path: Option<PathBuf>,
    entries: Vec<KnownHostEntry>,
}

impl KnownHostsStore {
    /// Parses `known_hosts` lines into an in-memory store.
    #[must_use]
    pub fn parse(content: &str) -> Self {
        let mut entries = Vec::new();
        for raw_line in content.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with('@') {
                continue;
            }
            let mut fields = line.split_whitespace();
            let Some(hosts) = fields.next() else {
                continue;
            };
            let Some(key_type) = fields.next() else {
                continue;
            };
            let Some(key_material) = fields.next() else {
                continue;
            };
            for pattern in hosts.split(',').filter(|p| !p.is_empty()) {
                entries.push(KnownHostEntry {
                    host_pattern: pattern.to_owned(),
                    key_type: key_type.to_owned(),
                    key_material: key_material.to_owned(),
                });
            }
        }
        Self {
            path: None,
            entries,
        }
    }

    /// Loads `known_hosts` from `path`, returning an empty store if the file does not exist yet.
    pub fn load(path: PathBuf) -> io::Result<Self> {
        if !path.exists() {
            return Ok(Self {
                path: Some(path),
                entries: Vec::new(),
            });
        }
        let content = fs::read_to_string(&path)?;
        let mut store = Self::parse(&content);
        store.path = Some(path);
        Ok(store)
    }

    /// Returns all parsed known-host records.
    #[must_use]
    pub fn entries(&self) -> &[KnownHostEntry] {
        &self.entries
    }

    /// Verifies `presented_key` (either a `SHA256:...` fingerprint or raw base64 public key)
    /// against entries matching `(host, port)`.
    #[must_use]
    pub fn verify(&self, host: &str, port: u16, presented_key: &str) -> HostKeyDecision {
        let pattern = format_host_pattern(host, port);
        let presented_norm = presented_key.trim();
        let mut expected_for_host: Option<&str> = None;

        for entry in &self.entries {
            if !host_pattern_matches(&entry.host_pattern, &pattern) {
                continue;
            }
            if entry.key_material == presented_norm {
                return HostKeyDecision::Trusted;
            }
            if expected_for_host.is_none() {
                expected_for_host = Some(entry.key_material.as_str());
            }
        }

        match expected_for_host {
            Some(expected) => HostKeyDecision::Mismatch {
                expected: expected.to_owned(),
                actual: presented_norm.to_owned(),
            },
            None => HostKeyDecision::Unknown,
        }
    }

    /// Adds a trusted host entry in memory and appends it to disk when backed by a file path.
    pub fn trust_and_save(
        &mut self,
        host: &str,
        port: u16,
        key_type: &str,
        key_material: &str,
    ) -> io::Result<()> {
        validate_sftp_host(host)?;
        let pattern = format_host_pattern(host, port);
        let entry = KnownHostEntry {
            host_pattern: pattern.clone(),
            key_type: key_type.trim().to_owned(),
            key_material: key_material.trim().to_owned(),
        };
        if !self.entries.contains(&entry) {
            self.entries.push(entry.clone());
            if let Some(path) = &self.path {
                if let Some(parent) = path.parent()
                    && !parent.as_os_str().is_empty()
                {
                    fs::create_dir_all(parent)?;
                }
                let mut file = fs::OpenOptions::new().create(true).append(true).open(path)?;
                writeln!(
                    file,
                    "{} {} {}",
                    entry.host_pattern, entry.key_type, entry.key_material
                )?;
            }
        }
        Ok(())
    }
}

/// Formats an OpenSSH `known_hosts` host pattern (`host` for port 22, `[host]:port` otherwise).
#[must_use]
pub fn format_host_pattern(host: &str, port: u16) -> String {
    let normalized = host.trim().to_ascii_lowercase();
    if port == 22 || port == 0 {
        normalized
    } else {
        format!("[{normalized}]:{port}")
    }
}

/// Checks an observed server fingerprint against `profile.host_fingerprint` (`SHA256:...`).
#[must_use]
pub fn verify_expected_fingerprint(
    expected: Option<&str>,
    observed: &str,
) -> HostKeyDecision {
    let Some(exp) = expected.map(str::trim).filter(|s| !s.is_empty()) else {
        return HostKeyDecision::Unknown;
    };
    let obs = observed.trim();
    if exp == obs {
        HostKeyDecision::Trusted
    } else {
        HostKeyDecision::Mismatch {
            expected: exp.to_owned(),
            actual: obs.to_owned(),
        }
    }
}

/// Validates an SFTP hostname against option injection (`-...`), whitespace, and control chars.
pub fn validate_sftp_host(host: &str) -> io::Result<()> {
    let trimmed = host.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed
            .bytes()
            .any(|b| b <= 0x20 || b == 0x7f || matches!(b, b'@' | b'/' | b'\\' | b';' | b'|'))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("unsafe SFTP hostname '{host}'"),
        ));
    }
    Ok(())
}

/// Validates an SFTP username against option injection and shell/control characters.
pub fn validate_sftp_username(username: &str) -> io::Result<()> {
    let trimmed = username.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed
            .bytes()
            .any(|b| b <= 0x20 || b == 0x7f || matches!(b, b'@' | b'/' | b'\\' | b';' | b'|'))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("unsafe SFTP username '{username}'"),
        ));
    }
    Ok(())
}

/// Validates a remote SFTP path against control characters, NUL bytes, and CR/LF injection.
pub fn validate_sftp_path(path: &str) -> io::Result<()> {
    if path.is_empty() || path.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "SFTP path contains forbidden control character",
        ));
    }
    Ok(())
}

/// SFTP client backed by strictly validated OpenSSH batch sessions + `known_hosts` enforcement.
#[derive(Debug, Clone)]
pub struct SftpClient {
    known_hosts_path: Option<PathBuf>,
    sftp_executable: Option<PathBuf>,
}

impl Default for SftpClient {
    fn default() -> Self {
        Self::new()
    }
}

impl SftpClient {
    /// Creates an SFTP client using the default system OpenSSH `sftp.exe` and user `known_hosts`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            known_hosts_path: default_known_hosts_path(),
            sftp_executable: locate_openssh_tool("sftp.exe"),
        }
    }

    /// Overrides the `known_hosts` path used for strict host-key verification.
    #[must_use]
    pub fn with_known_hosts(mut self, path: PathBuf) -> Self {
        self.known_hosts_path = Some(path);
        self
    }

    fn verify_profile_host_key(&self, profile: &RemoteConnectionProfile) -> io::Result<()> {
        let Some(expected_fp) = profile
            .host_fingerprint
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return Ok(());
        };
        let port = if profile.port == 0 { 22 } else { profile.port };
        let observed = probe_host_fingerprints(&profile.host, port)?;
        if observed.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "could not probe SSH host fingerprint for verification",
            ));
        }
        let matched = observed
            .iter()
            .any(|(_, fp)| verify_expected_fingerprint(Some(expected_fp), fp) == HostKeyDecision::Trusted);
        if !matched {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!(
                    "SSH host key fingerprint mismatch for '{}:{}'",
                    profile.host, port
                ),
            ));
        }
        Ok(())
    }

    fn run_batch(
        &self,
        profile: &RemoteConnectionProfile,
        batch_script: &str,
    ) -> io::Result<String> {
        validate_sftp_host(&profile.host)?;
        validate_sftp_username(&profile.username)?;
        self.verify_profile_host_key(profile)?;

        let sftp_exe = self
            .sftp_executable
            .clone()
            .or_else(|| locate_openssh_tool("sftp.exe"))
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    "OpenSSH client (sftp.exe) is not installed on this Windows machine",
                )
            })?;

        let port = if profile.port == 0 { 22 } else { profile.port };
        let destination = format!("{}@{}", profile.username.trim(), profile.host.trim());

        let mut cmd = Command::new(sftp_exe);
        cmd.creation_flags(CREATE_NO_WINDOW_FLAG)
            .arg("-b")
            .arg("-")
            .arg("-o")
            .arg("BatchMode=yes")
            .arg("-o")
            .arg("StrictHostKeyChecking=yes")
            .arg("-o")
            .arg("ConnectTimeout=10")
            .arg("-P")
            .arg(port.to_string());
        if let Some(kh) = &self.known_hosts_path {
            cmd.arg("-o")
                .arg(format!("UserKnownHostsFile={}", kh.display()));
        }
        cmd.arg("--")
            .arg(destination)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd.spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(batch_script.as_bytes())?;
            stdin.flush()?;
        }
        let output = child.wait_with_output()?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            let kind = if stderr.to_ascii_lowercase().contains("permission denied")
                || stderr.to_ascii_lowercase().contains("host key verification failed")
            {
                io::ErrorKind::PermissionDenied
            } else if stderr.to_ascii_lowercase().contains("no such file") {
                io::ErrorKind::NotFound
            } else {
                io::ErrorKind::Other
            };
            return Err(io::Error::new(
                kind,
                if stderr.is_empty() {
                    format!("sftp exited with status {}", output.status)
                } else {
                    format!("sftp failed: {stderr}")
                },
            ));
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }
}

impl RemoteFilesystem for SftpClient {
    fn protocol(&self) -> RemoteProtocol {
        RemoteProtocol::Sftp
    }

    fn list_dir(
        &self,
        uri: &RemoteUri,
        profile: &RemoteConnectionProfile,
        _credentials: &dyn RemoteCredentialStore,
    ) -> io::Result<Vec<FileEntry>> {
        validate_sftp_path(&uri.path)?;
        let script = format!("ls -la {}\n", quote_sftp_arg(&uri.path));
        let stdout = self.run_batch(profile, &script)?;
        Ok(parse_sftp_ls_output(&stdout, uri))
    }

    fn read_bytes(
        &self,
        uri: &RemoteUri,
        profile: &RemoteConnectionProfile,
        _credentials: &dyn RemoteCredentialStore,
        max_bytes: usize,
    ) -> io::Result<Vec<u8>> {
        validate_sftp_path(&uri.path)?;
        let temp = TempFileGuard::new("get");
        let script = format!(
            "get {} {}\n",
            quote_sftp_arg(&uri.path),
            quote_sftp_arg(&temp.path.to_string_lossy())
        );
        self.run_batch(profile, &script)?;
        let meta = fs::metadata(&temp.path)?;
        if meta.len() > max_bytes as u64 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("SFTP file exceeds safety cap of {max_bytes} bytes"),
            ));
        }
        fs::read(&temp.path)
    }

    fn write_bytes(
        &self,
        uri: &RemoteUri,
        profile: &RemoteConnectionProfile,
        _credentials: &dyn RemoteCredentialStore,
        data: &[u8],
    ) -> io::Result<()> {
        validate_sftp_path(&uri.path)?;
        let temp = TempFileGuard::new("put");
        fs::write(&temp.path, data)?;
        let script = format!(
            "put {} {}\n",
            quote_sftp_arg(&temp.path.to_string_lossy()),
            quote_sftp_arg(&uri.path)
        );
        self.run_batch(profile, &script)?;
        Ok(())
    }

    fn create_dir(
        &self,
        uri: &RemoteUri,
        profile: &RemoteConnectionProfile,
        _credentials: &dyn RemoteCredentialStore,
    ) -> io::Result<()> {
        validate_sftp_path(&uri.path)?;
        let script = format!("mkdir {}\n", quote_sftp_arg(&uri.path));
        self.run_batch(profile, &script)?;
        Ok(())
    }

    fn remove(
        &self,
        uri: &RemoteUri,
        is_dir: bool,
        profile: &RemoteConnectionProfile,
        _credentials: &dyn RemoteCredentialStore,
    ) -> io::Result<()> {
        validate_sftp_path(&uri.path)?;
        let verb = if is_dir { "rmdir" } else { "rm" };
        let script = format!("{verb} {}\n", quote_sftp_arg(&uri.path));
        self.run_batch(profile, &script)?;
        Ok(())
    }

    fn rename(
        &self,
        from: &RemoteUri,
        to: &RemoteUri,
        profile: &RemoteConnectionProfile,
        _credentials: &dyn RemoteCredentialStore,
    ) -> io::Result<()> {
        validate_sftp_path(&from.path)?;
        validate_sftp_path(&to.path)?;
        let script = format!(
            "rename {} {}\n",
            quote_sftp_arg(&from.path),
            quote_sftp_arg(&to.path)
        );
        self.run_batch(profile, &script)?;
        Ok(())
    }
}

/// Parses OpenSSH `sftp> ls -la` output lines into [`FileEntry`] records.
#[must_use]
pub fn parse_sftp_ls_output(output: &str, base_uri: &RemoteUri) -> Vec<FileEntry> {
    let mut entries = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("sftp>")
            || trimmed
                .get(..6)
                .is_some_and(|p| p.eq_ignore_ascii_case("total "))
        {
            continue;
        }
        if let Some(entry) = parse_unix_list_line(trimmed, base_uri) {
            entries.push(entry);
        }
    }
    entries
}

/// Probes an SSH server's host key fingerprints (`(key_type, SHA256:...)`) using system OpenSSH
/// `ssh-keyscan.exe` and `ssh-keygen.exe` when available.
pub fn probe_host_fingerprints(host: &str, port: u16) -> io::Result<Vec<(String, String)>> {
    validate_sftp_host(host)?;
    let keyscan = locate_openssh_tool("ssh-keyscan.exe").ok_or_else(|| {
        io::Error::new(io::ErrorKind::NotFound, "ssh-keyscan.exe not found on system")
    })?;
    let keygen = locate_openssh_tool("ssh-keygen.exe").ok_or_else(|| {
        io::Error::new(io::ErrorKind::NotFound, "ssh-keygen.exe not found on system")
    })?;

    let scan_out = Command::new(keyscan)
        .creation_flags(CREATE_NO_WINDOW_FLAG)
        .arg("-T")
        .arg("5")
        .arg("-p")
        .arg(port.to_string())
        .arg("--")
        .arg(host.trim())
        .output()?;
    if !scan_out.status.success() || scan_out.stdout.is_empty() {
        return Err(io::Error::other(format!(
            "ssh-keyscan failed for '{host}:{port}'"
        )));
    }

    let mut child = Command::new(keygen)
        .creation_flags(CREATE_NO_WINDOW_FLAG)
        .arg("-lf")
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(&scan_out.stdout)?;
    }
    let out = child.wait_with_output()?;
    if !out.status.success() {
        return Err(io::Error::other("ssh-keygen fingerprint derivation failed"));
    }

    let text = String::from_utf8_lossy(&out.stdout);
    let mut results = Vec::new();
    for line in text.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 2 && parts[1].starts_with("SHA256:") {
            let key_type = parts
                .last()
                .map_or("SSH", |s| s.trim_matches(|c| c == '(' || c == ')'))
                .to_owned();
            results.push((key_type, parts[1].to_owned()));
        }
    }
    Ok(results)
}

fn host_pattern_matches(entry_pattern: &str, target: &str) -> bool {
    let ep = entry_pattern.trim();
    if ep.starts_with('|') {
        // Hashed known_hosts entries (`|1|...`) are not matched without HMAC-SHA1 salt decode.
        return false;
    }
    ep.eq_ignore_ascii_case(target)
}

fn quote_sftp_arg(arg: &str) -> String {
    let escaped = arg.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}

fn default_known_hosts_path() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(|home| PathBuf::from(home).join(".ssh").join("known_hosts"))
}

fn locate_openssh_tool(name: &str) -> Option<PathBuf> {
    if let Some(sysroot) = std::env::var_os("SystemRoot") {
        let candidate = PathBuf::from(sysroot)
            .join("System32")
            .join("OpenSSH")
            .join(name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

struct TempFileGuard {
    path: PathBuf,
}

impl TempFileGuard {
    fn new(tag: &str) -> Self {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nanofiles-sftp-{tag}-{}-{seq}.tmp",
            std::process::id()
        ));
        Self { path }
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if Path::new(&self.path).exists() {
            let _ = fs::remove_file(&self.path);
        }
    }
}
