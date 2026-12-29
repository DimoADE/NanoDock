//! Fast SMB/UNC reachability probing and short-TTL negative cache (`FS-P0-03`).
//!
//! Prevents 20–45 second Win32 SMB timeouts when navigating to offline UNC hosts or stale mapped
//! drives by performing a short-timeout TCP/445 probe and caching unreachable hosts for a bounded
//! TTL (default 15 seconds).

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::path::Path;
use std::sync::{Mutex, OnceLock, mpsc};
use std::thread;
use std::time::{Duration, Instant};

/// Standard Microsoft SMB-over-TCP port.
pub const SMB_PORT: u16 = 445;
/// Default short connect/resolve timeout for SMB reachability probing.
pub const DEFAULT_PROBE_TIMEOUT: Duration = Duration::from_millis(750);
/// Default negative-cache TTL for unreachable SMB hosts.
pub const DEFAULT_NEGATIVE_TTL: Duration = Duration::from_secs(15);
/// Maximum resolved socket addresses attempted within one probe budget.
const MAX_PROBE_ADDRS: usize = 4;

#[derive(Debug, Clone)]
struct ProbeRecord {
    failed_at: Instant,
    kind: io::ErrorKind,
    reason: String,
}

/// Thread-safe negative cache and short-timeout TCP/445 prober for SMB hosts.
pub struct NetProbeCache {
    negative_ttl: Duration,
    entries: Mutex<HashMap<String, ProbeRecord>>,
}

impl Default for NetProbeCache {
    fn default() -> Self {
        Self::new(DEFAULT_NEGATIVE_TTL)
    }
}

impl NetProbeCache {
    /// Creates a new `NetProbeCache` with a custom negative-cache TTL.
    #[must_use]
    pub fn new(negative_ttl: Duration) -> Self {
        Self {
            negative_ttl,
            entries: Mutex::new(HashMap::new()),
        }
    }

    /// Probes whether `host` accepts SMB connections on TCP port 445 within `timeout`.
    ///
    /// - Local/loopback and WSL virtual hosts (`localhost`, `127.0.0.1`, `::1`, `wsl$`,
    ///   `wsl.localhost`) bypass probing and return `Ok(())` immediately.
    /// - Hosts with an unexpired negative-cache record return an offline error in sub-millisecond
    ///   time without issuing any network I/O.
    pub fn probe_smb_host(&self, host: &str, timeout: Duration) -> io::Result<()> {
        let norm = normalize_host(host);
        if norm.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "empty SMB host name",
            ));
        }
        if is_local_or_virtual_host(&norm) {
            return Ok(());
        }
        self.probe_host_port(&norm, SMB_PORT, timeout)
    }

    /// Probes an explicit `(host, port)` target using the same negative cache and bounded timeout.
    pub fn probe_host_port(&self, host: &str, port: u16, timeout: Duration) -> io::Result<()> {
        let norm = normalize_host(host);
        if norm.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "empty SMB host name",
            ));
        }

        if let Some(cached_err) = self.check_negative_cache(&norm) {
            return Err(cached_err);
        }

        let effective_timeout = if timeout.is_zero() {
            DEFAULT_PROBE_TIMEOUT
        } else {
            timeout
        };
        let deadline = Instant::now() + effective_timeout;

        let result = resolve_host_addrs(&norm, port, effective_timeout)
            .and_then(|addrs| probe_tcp_addrs(&norm, port, &addrs, deadline));

        match result {
            Ok(()) => {
                if let Ok(mut map) = self.entries.lock() {
                    map.remove(&norm);
                }
                Ok(())
            }
            Err(err) => {
                self.record_failure(&norm, err.kind(), err.to_string());
                Err(err)
            }
        }
    }

    /// Extracts a UNC host from `path` (if any) and probes it via [`Self::probe_smb_host`].
    /// Non-UNC paths and WSL paths return `Ok(())` immediately.
    pub fn probe_path(&self, path: &Path, timeout: Duration) -> io::Result<()> {
        let Some(host) = extract_unc_host(path) else {
            return Ok(());
        };
        self.probe_smb_host(&host, timeout)
    }

    /// Invalidates any negative-cache record for `host` so a user-triggered retry probes fresh.
    pub fn invalidate_host(&self, host: &str) {
        let norm = normalize_host(host);
        if norm.is_empty() {
            return;
        }
        if let Ok(mut map) = self.entries.lock() {
            map.remove(&norm);
        }
    }

    /// Explicitly marks `host` as offline in the negative cache (e.g. after an I/O disconnect).
    pub fn mark_offline(&self, host: &str, reason: impl Into<String>) {
        let norm = normalize_host(host);
        if norm.is_empty() || is_local_or_virtual_host(&norm) {
            return;
        }
        self.record_failure(&norm, io::ErrorKind::HostUnreachable, reason.into());
    }

    /// Returns `true` when `host` currently has an unexpired offline cache entry.
    #[must_use]
    pub fn is_cached_offline(&self, host: &str) -> bool {
        let norm = normalize_host(host);
        if norm.is_empty() {
            return false;
        }
        self.check_negative_cache(&norm).is_some()
    }

    /// Clears all cached offline host entries.
    pub fn clear(&self) {
        if let Ok(mut map) = self.entries.lock() {
            map.clear();
        }
    }

    fn check_negative_cache(&self, norm: &str) -> Option<io::Error> {
        let mut map = self.entries.lock().ok()?;
        let rec = map.get(norm)?;
        if rec.failed_at.elapsed() < self.negative_ttl {
            return Some(io::Error::new(
                rec.kind,
                format!("SMB host '{norm}' is offline (cached): {}", rec.reason),
            ));
        }
        map.remove(norm);
        None
    }

    fn record_failure(&self, norm: &str, kind: io::ErrorKind, reason: String) {
        if let Ok(mut map) = self.entries.lock() {
            map.insert(
                norm.to_owned(),
                ProbeRecord {
                    failed_at: Instant::now(),
                    kind,
                    reason,
                },
            );
        }
    }
}

static GLOBAL_NET_PROBE: OnceLock<NetProbeCache> = OnceLock::new();

/// Returns the process-wide shared [`NetProbeCache`] instance.
#[must_use]
pub fn global_net_probe() -> &'static NetProbeCache {
    GLOBAL_NET_PROBE.get_or_init(NetProbeCache::default)
}

/// Probes an SMB host on TCP port 445 using the global shared negative cache.
pub fn probe_smb_host(host: &str, timeout: Duration) -> io::Result<()> {
    global_net_probe().probe_smb_host(host, timeout)
}

/// Clears the global negative-cache entry for `host` (called when the user clicks "Retry").
pub fn invalidate_host(host: &str) {
    global_net_probe().invalidate_host(host);
}

/// Extracts the SMB server host name from a UNC path (`\\server\share`, `\\server`, or
/// `\\?\UNC\server\share`), excluding local paths, device paths, and WSL virtual roots
/// (`wsl$` / `wsl.localhost`).
#[must_use]
pub fn extract_unc_host(path: &Path) -> Option<String> {
    let raw = path.to_string_lossy().replace('/', "\\");
    let trimmed = raw.trim();

    let after_prefix = if trimmed
        .get(..8)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(r"\\?\unc\"))
    {
        &trimmed[8..]
    } else {
        let rest = trimmed.strip_prefix(r"\\")?;
        if rest.starts_with("?\\") || rest.starts_with(".\\") || rest == "?" || rest == "." {
            return None;
        }
        rest
    };

    let host = after_prefix.split('\\').next().unwrap_or("").trim();
    if host.is_empty()
        || host.eq_ignore_ascii_case("wsl$")
        || host.eq_ignore_ascii_case("wsl.localhost")
    {
        return None;
    }
    Some(host.to_owned())
}

fn normalize_host(host: &str) -> String {
    host.trim().trim_matches('\\').to_ascii_lowercase()
}

fn is_local_or_virtual_host(normalized_lower: &str) -> bool {
    matches!(
        normalized_lower,
        "localhost" | "127.0.0.1" | "::1" | "[::1]" | "." | "wsl$" | "wsl.localhost"
    )
}

fn resolve_host_addrs(host: &str, port: u16, timeout: Duration) -> io::Result<Vec<SocketAddr>> {
    let ip_candidate = host
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(host);
    if let Ok(ip) = ip_candidate.parse::<IpAddr>() {
        return Ok(vec![SocketAddr::new(ip, port)]);
    }

    let host_owned = host.to_owned();
    let (tx, rx) = mpsc::sync_channel::<io::Result<Vec<SocketAddr>>>(1);
    let spawn_res = thread::Builder::new()
        .name("nanofiles-smb-dns".into())
        .spawn(move || {
            let resolved = (host_owned.as_str(), port)
                .to_socket_addrs()
                .map(|iter| iter.take(MAX_PROBE_ADDRS).collect::<Vec<_>>());
            let _ = tx.send(resolved);
        });
    if let Err(err) = spawn_res {
        return Err(io::Error::new(
            io::ErrorKind::HostUnreachable,
            format!("failed to spawn DNS lookup for SMB host '{host}': {err}"),
        ));
    }

    match rx.recv_timeout(timeout) {
        Ok(Ok(addrs)) if !addrs.is_empty() => Ok(addrs),
        Ok(Ok(_)) => Err(io::Error::new(
            io::ErrorKind::HostUnreachable,
            format!("SMB host '{host}' resolved to no network addresses"),
        )),
        Ok(Err(err)) => Err(io::Error::new(
            io::ErrorKind::HostUnreachable,
            format!("cannot resolve SMB host '{host}': {err}"),
        )),
        Err(_) => Err(io::Error::new(
            io::ErrorKind::TimedOut,
            format!(
                "SMB host '{host}' lookup timed out after {} ms",
                timeout.as_millis()
            ),
        )),
    }
}

fn probe_tcp_addrs(host: &str, port: u16, addrs: &[SocketAddr], deadline: Instant) -> io::Result<()> {
    let mut last_err: Option<io::Error> = None;
    for addr in addrs.iter().take(MAX_PROBE_ADDRS) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("SMB host '{host}' unreachable (TCP {port} probe timed out)"),
            ));
        }
        match TcpStream::connect_timeout(addr, remaining) {
            Ok(_stream) => return Ok(()),
            Err(err) => last_err = Some(err),
        }
    }

    match last_err {
        Some(err) if err.kind() == io::ErrorKind::TimedOut => Err(io::Error::new(
            io::ErrorKind::TimedOut,
            format!("SMB host '{host}' unreachable (TCP {SMB_PORT} timed out)"),
        )),
        Some(err) => Err(io::Error::new(
            io::ErrorKind::HostUnreachable,
            format!("SMB host '{host}' is offline or refused TCP {SMB_PORT}: {err}"),
        )),
        None => Err(io::Error::new(
            io::ErrorKind::HostUnreachable,
            format!("SMB host '{host}' has no reachable TCP {SMB_PORT} endpoint"),
        )),
    }
}
