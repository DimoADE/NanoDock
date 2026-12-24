use std::collections::HashMap;
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rune_script::runtime::{Object, VmError, VmResult};
use rune_script::{ContextError, Module, ToValue};
use ureq::config::Config;
use ureq::http::Uri;
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::DefaultConnector;

use crate::host::context::{HostExecSlot, current_exec_ctx};

const MAX_RESPONSE_BYTES: usize = 256 * 1024;
const MAX_CACHE_ENTRIES: usize = 64;
const MAX_CACHE_BYTES: usize = 4 * 1024 * 1024;
const HTTP_TIMEOUT_SECS: u64 = 8;
const ERROR_RETRY_BACKOFF: Duration = Duration::from_secs(8);
const INFLIGHT_STALE_TIMEOUT: Duration = Duration::from_secs(12);
const NET_WORKER_THREADS: usize = 2;

pub(crate) type SwrArcLookup = (&'static str, Option<(u64, Arc<str>)>, Option<String>);

type FetchFn = Arc<dyn Fn(&str) -> Result<String, String> + Send + Sync>;
type InFlightMap = HashMap<String, (Instant, Vec<u64>)>;

/// Checks IPv4/IPv6 against SSRF deny ranges (loopback, RFC1918, link-local, CGNAT, ULA,
/// unspecified, multicast, and IPv4-mapped IPv6).
pub fn is_ssrf_blocked_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_blocked_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_blocked_v4(mapped);
            }
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || is_ipv6_ula(v6)
                || is_ipv6_link_local(v6)
        }
    }
}

fn is_blocked_v4(ip: Ipv4Addr) -> bool {
    let oct = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_unspecified()
        || ip.is_multicast()
        || ip.is_broadcast()
        || oct[0] == 0
        || (oct[0] == 100 && (64..=127).contains(&oct[1]))
        || (oct[0] == 192 && oct[1] == 0 && (oct[2] == 0 || oct[2] == 2))
}

fn is_hard_blocked_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_blocked_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_blocked_v4(mapped);
            }
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || is_ipv6_link_local(v6)
        }
    }
}

#[inline]
fn is_ipv6_ula(ip: Ipv6Addr) -> bool {
    (ip.segments()[0] & 0xfe00) == 0xfc00
}

#[inline]
fn is_ipv6_link_local(ip: Ipv6Addr) -> bool {
    (ip.segments()[0] & 0xffc0) == 0xfe80
}

fn parse_proxy_authority(raw: &str) -> Option<(String, u16)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let with_scheme = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };
    let uri: Uri = with_scheme.parse().ok()?;
    let auth = uri.authority()?;
    let host = auth.host().trim_matches(['[', ']']).to_ascii_lowercase();
    if host.is_empty() {
        return None;
    }
    let port = auth.port_u16().unwrap_or(match uri.scheme_str() {
        Some("https") => 443,
        Some("socks5" | "socks5h") => 1080,
        _ => 80,
    });
    Some((host, port))
}

fn resolve_env_proxy_authority() -> Option<(String, u16)> {
    for var in ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"] {
        if let Ok(val) = std::env::var(var)
            && let Some(parsed) = parse_proxy_authority(&val)
        {
            return Some(parsed);
        }
    }
    None
}

/// Custom `ureq` resolver rejecting any hostname whose resolved IPs include blocked private/local ranges.
#[derive(Clone, Debug, Default)]
pub struct SsrfSafeResolver {
    proxy_authority: Option<(String, u16)>,
}

impl SsrfSafeResolver {
    /// Builds a resolver aware of any explicit `HTTPS_PROXY`/`ALL_PROXY` tunnel endpoint.
    pub fn from_env() -> Self {
        Self {
            proxy_authority: resolve_env_proxy_authority(),
        }
    }

    fn is_configured_proxy(&self, uri: &Uri) -> bool {
        let Some((proxy_host, proxy_port)) = &self.proxy_authority else {
            return false;
        };
        let Some(auth) = uri.authority() else {
            return false;
        };
        let host = auth.host().trim_matches(['[', ']']).to_ascii_lowercase();
        let port = auth.port_u16().unwrap_or(match uri.scheme_str() {
            Some("https") => 443,
            _ => 80,
        });
        host == *proxy_host && port == *proxy_port
    }
}

impl Resolver for SsrfSafeResolver {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        _timeout: ureq::unversioned::transport::NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let Some(scheme) = uri.scheme() else {
            return Err(ureq::Error::HostNotFound);
        };
        let Some(authority) = uri.authority() else {
            return Err(ureq::Error::HostNotFound);
        };
        let allow_proxy = self.is_configured_proxy(uri)
            && matches!(scheme.as_str(), "http" | "https");
        if !allow_proxy && scheme.as_str() != "https" {
            return Err(ureq::Error::HostNotFound);
        }
        let Some(host_port) = DefaultResolver::host_and_port(scheme, authority) else {
            return Err(ureq::Error::HostNotFound);
        };
        let addrs: Vec<SocketAddr> = host_port.to_socket_addrs()?.collect();
        if addrs.is_empty() {
            return Err(ureq::Error::HostNotFound);
        }
        let family = config.ip_family();
        let mut out = self.empty();
        if allow_proxy {
            for addr in family.keep_wanted(addrs.into_iter()) {
                if out.len() < 16 {
                    out.push(addr);
                }
            }
        } else {
            if addrs.iter().any(|addr| is_hard_blocked_ip(addr.ip())) {
                return Err(ureq::Error::HostNotFound);
            }
            let safe = addrs.into_iter().filter(|addr| !is_ssrf_blocked_ip(addr.ip()));
            for addr in family.keep_wanted(safe) {
                if out.len() < 16 {
                    out.push(addr);
                }
            }
        }
        if out.is_empty() {
            Err(ureq::Error::HostNotFound)
        } else {
            Ok(out)
        }
    }
}

#[derive(Clone, Debug)]
struct SwrEntry {
    body_json: Option<Arc<str>>,
    fetched_at: Instant,
    version: u64,
    last_access: Arc<AtomicU64>,
    retry_not_before: Option<Instant>,
    last_error: Option<String>,
}

impl SwrEntry {
    fn estimated_bytes(&self, url: &str) -> usize {
        url.len()
            + self.body_json.as_deref().map_or(0, str::len)
            + self.last_error.as_deref().map_or(0, str::len)
    }
}

#[derive(Default)]
struct SwrCacheState {
    entries: HashMap<String, SwrEntry>,
    total_bytes: usize,
    next_version: u64,
}

impl SwrCacheState {
    fn next_ver(&mut self) -> u64 {
        self.next_version = self.next_version.wrapping_add(1).max(1);
        self.next_version
    }

    fn insert_body(
        &mut self,
        url: String,
        body: Arc<str>,
        fetched_at: Instant,
        access_tick: u64,
    ) {
        if let Some(old) = self.entries.remove(&url) {
            self.total_bytes = self.total_bytes.saturating_sub(old.estimated_bytes(&url));
        }
        let version = self.next_ver();
        let entry = SwrEntry {
            body_json: Some(body),
            fetched_at,
            version,
            last_access: Arc::new(AtomicU64::new(access_tick)),
            retry_not_before: None,
            last_error: None,
        };
        self.total_bytes = self.total_bytes.saturating_add(entry.estimated_bytes(&url));
        self.entries.insert(url.clone(), entry);
        self.evict_if_needed(&url);
    }

    fn record_error(
        &mut self,
        url: String,
        err_msg: String,
        now: Instant,
        retry_until: Instant,
        access_tick: u64,
    ) {
        if let Some(existing) = self.entries.get_mut(&url) {
            let old_bytes = existing.estimated_bytes(&url);
            existing.retry_not_before = Some(retry_until);
            existing.last_error = Some(err_msg);
            existing.last_access.store(access_tick, Ordering::Relaxed);
            let new_bytes = existing.estimated_bytes(&url);
            self.total_bytes = self.total_bytes.saturating_sub(old_bytes).saturating_add(new_bytes);
            self.evict_if_needed(&url);
            return;
        }
        let version = self.next_ver();
        let entry = SwrEntry {
            body_json: None,
            fetched_at: now,
            version,
            last_access: Arc::new(AtomicU64::new(access_tick)),
            retry_not_before: Some(retry_until),
            last_error: Some(err_msg),
        };
        self.total_bytes = self.total_bytes.saturating_add(entry.estimated_bytes(&url));
        self.entries.insert(url.clone(), entry);
        self.evict_if_needed(&url);
    }

    fn evict_if_needed(&mut self, protected_url: &str) {
        while self.entries.len() > MAX_CACHE_ENTRIES || self.total_bytes > MAX_CACHE_BYTES {
            let victim = self
                .entries
                .iter()
                .filter(|(k, _)| k.as_str() != protected_url)
                .min_by_key(|(_, e)| e.last_access.load(Ordering::Relaxed))
                .map(|(k, _)| k.clone());
            let Some(victim_key) = victim else {
                break;
            };
            if let Some(removed) = self.entries.remove(&victim_key) {
                self.total_bytes = self
                    .total_bytes
                    .saturating_sub(removed.estimated_bytes(&victim_key));
            }
        }
    }
}

struct FetchJob {
    url: String,
}

/// Multi-worker non-blocking Stale-While-Revalidate (SWR) HTTPS JSON cache & fetcher.
pub struct SwrNetService {
    cache: Arc<RwLock<SwrCacheState>>,
    access_clock: Arc<AtomicU64>,
    in_flight: Arc<Mutex<InFlightMap>>,
    tx: Mutex<Option<mpsc::SyncSender<FetchJob>>>,
    on_complete: Option<Arc<dyn Fn(u64) + Send + Sync>>,
    shutdown: Arc<AtomicBool>,
    join_handles: Mutex<Vec<JoinHandle<()>>>,
}

impl Default for SwrNetService {
    fn default() -> Self {
        Self::new_headless()
    }
}

impl SwrNetService {
    /// Creates a cache-only SWR service with no background thread (used for unit tests/offline audit).
    pub fn new_headless() -> Self {
        Self {
            cache: Arc::new(RwLock::new(SwrCacheState::default())),
            access_clock: Arc::new(AtomicU64::new(1)),
            in_flight: Arc::new(Mutex::new(HashMap::new())),
            tx: Mutex::new(None),
            on_complete: None,
            shutdown: Arc::new(AtomicBool::new(false)),
            join_handles: Mutex::new(Vec::new()),
        }
    }

    /// Starts the dedicated `widget-net-io` worker pool notifying `on_complete(instance_id)`.
    pub fn start(on_complete: Arc<dyn Fn(u64) + Send + Sync>) -> Self {
        Self::start_with_fetcher(
            on_complete,
            Arc::new(|url| execute_https_json_fetch(shared_ssrf_safe_agent(), url)),
        )
    }

    pub(crate) fn start_with_fetcher(
        on_complete: Arc<dyn Fn(u64) + Send + Sync>,
        fetcher: FetchFn,
    ) -> Self {
        let cache = Arc::new(RwLock::new(SwrCacheState::default()));
        let access_clock = Arc::new(AtomicU64::new(1));
        let in_flight = Arc::new(Mutex::new(HashMap::new()));
        let shutdown = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::sync_channel::<FetchJob>(64);
        let shared_rx = Arc::new(Mutex::new(rx));

        let mut handles = Vec::with_capacity(NET_WORKER_THREADS);
        for idx in 0..NET_WORKER_THREADS {
            let rx_w = Arc::clone(&shared_rx);
            let cache_w = Arc::clone(&cache);
            let clock_w = Arc::clone(&access_clock);
            let inflight_w = Arc::clone(&in_flight);
            let stop_w = Arc::clone(&shutdown);
            let done_w = Arc::clone(&on_complete);
            let fetch_w = Arc::clone(&fetcher);
            if let Ok(h) = thread::Builder::new()
                .name(format!("widget-net-io-{idx}"))
                .spawn(move || {
                    run_net_worker(rx_w, stop_w, cache_w, clock_w, inflight_w, done_w, fetch_w);
                })
            {
                handles.push(h);
            }
        }

        Self {
            cache,
            access_clock,
            in_flight,
            tx: Mutex::new(Some(tx)),
            on_complete: Some(on_complete),
            shutdown,
            join_handles: Mutex::new(handles),
        }
    }

    /// Returns `true` when backed by a live `widget-net-io` background worker pool.
    pub fn is_live(&self) -> bool {
        !self.shutdown.load(Ordering::Acquire)
            && self.tx.lock().ok().is_some_and(|g| g.is_some())
    }

    /// Wakes `widget-worker` for `instance_id` after an asynchronous host refresh completes.
    pub(crate) fn notify_instance(&self, instance_id: u64) {
        if instance_id != 0
            && !self.shutdown.load(Ordering::Acquire)
            && let Some(cb) = &self.on_complete
        {
            cb(instance_id);
        }
    }

    /// Seeds a deterministic cached JSON entry for offline audits and unit tests.
    pub fn seed_cache_entry(&self, url: &str, json_body: &str, age_secs: u64) {
        if let Ok(mut state) = self.cache.write() {
            let fetched_at = Instant::now()
                .checked_sub(Duration::from_secs(age_secs))
                .unwrap_or_else(Instant::now);
            let tick = self.access_clock.fetch_add(1, Ordering::Relaxed);
            state.insert_body(url.to_string(), Arc::from(json_body), fetched_at, tick);
        }
    }

    /// Validates HTTPS URL + `allow_domains` and performs instant non-blocking SWR cache lookup.
    pub fn get_json_cached(
        &self,
        url: &str,
        ttl_secs: u64,
        allow_domains: &[String],
    ) -> (String, Option<String>, Option<String>) {
        self.get_json_for_instance(0, url, ttl_secs, allow_domains)
    }

    /// Non-blocking SWR variant recording the triggering widget `instance_id` for wakeup.
    pub fn get_json_for_instance(
        &self,
        instance_id: u64,
        url: &str,
        ttl_secs: u64,
        allow_domains: &[String],
    ) -> (String, Option<String>, Option<String>) {
        let (status, body, err) =
            self.get_json_arc_for_instance(instance_id, url, ttl_secs, allow_domains);
        (status.to_string(), body.map(|(_, b)| b.to_string()), err)
    }

    /// Zero-copy SWR lookup returning `(status, Option<(version, Arc<str>)>, Option<error>)`.
    pub(crate) fn get_json_arc_for_instance(
        &self,
        instance_id: u64,
        url: &str,
        ttl_secs: u64,
        allow_domains: &[String],
    ) -> SwrArcLookup {
        if let Err(reason) = validate_fetch_url(url, allow_domains) {
            return ("error", None, Some(reason));
        }

        let ttl = Duration::from_secs(ttl_secs.max(5));
        let now = Instant::now();
        let cached = self.cache.read().ok().and_then(|state| {
            let entry = state.entries.get(url)?;
            let tick = self.access_clock.fetch_add(1, Ordering::Relaxed);
            entry.last_access.store(tick, Ordering::Relaxed);
            Some((
                entry.body_json.as_ref().map(Arc::clone),
                entry.version,
                entry.fetched_at,
                entry.retry_not_before,
                entry.last_error.clone(),
            ))
        });
        match cached {
            Some((body_opt, version, fetched_at, retry_not_before, last_error)) => {
                let backoff_active = retry_not_before.is_some_and(|until| now < until);
                if let Some(body) = body_opt {
                    if now.duration_since(fetched_at) <= ttl {
                        ("fresh", Some((version, body)), last_error)
                    } else {
                        if !backoff_active {
                            self.enqueue_refresh(url, instance_id);
                        }
                        ("stale", Some((version, body)), last_error)
                    }
                } else {
                    if !backoff_active {
                        self.enqueue_refresh(url, instance_id);
                    }
                    ("error", None, last_error)
                }
            }
            None => {
                self.enqueue_refresh(url, instance_id);
                ("loading", None, None)
            }
        }
    }

    /// Enqueues an immediate background refresh for `url` while preserving existing cached data
    /// (stale-while-revalidate) so manual refresh buttons never flash blank skeletons.
    pub(crate) fn trigger_refresh_for_instance(
        &self,
        instance_id: u64,
        url: &str,
        allow_domains: &[String],
    ) {
        if validate_fetch_url(url, allow_domains).is_ok() {
            self.enqueue_refresh(url, instance_id);
        }
    }

    fn enqueue_refresh(&self, url: &str, instance_id: u64) {
        let tx_opt = self.tx.lock().ok().and_then(|g| g.clone());
        let Some(tx) = tx_opt else {
            return;
        };
        if let Ok(mut inflight) = self.in_flight.lock() {
            if let Some((started, waiters)) = inflight.get_mut(url)
                && started.elapsed() < INFLIGHT_STALE_TIMEOUT
            {
                if instance_id != 0 && !waiters.contains(&instance_id) {
                    waiters.push(instance_id);
                }
                return;
            }
            let mut waiters = Vec::new();
            if instance_id != 0 {
                waiters.push(instance_id);
            }
            inflight.insert(url.to_string(), (Instant::now(), waiters));
        }
        if tx
            .try_send(FetchJob {
                url: url.to_string(),
            })
            .is_err()
            && let Ok(mut inflight) = self.in_flight.lock()
        {
            inflight.remove(url);
        }
    }

    /// Signals `widget-net-io` threads to exit immediately via channel disconnect without
    /// stalling the caller up to `HTTP_TIMEOUT_SECS` on in-flight socket handshakes.
    pub fn shutdown(&self) {
        self.shutdown.store(true, Ordering::Release);
        if let Ok(mut tx_guard) = self.tx.lock() {
            let _ = tx_guard.take();
        }
        if let Ok(mut handles) = self.join_handles.lock() {
            handles.clear();
        }
    }
}

impl Drop for SwrNetService {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Validates HTTPS scheme, non-IP hostname, and `allow_domains` membership.
pub fn validate_fetch_url(raw_url: &str, allow_domains: &[String]) -> Result<(), String> {
    let uri: Uri = raw_url
        .trim()
        .parse()
        .map_err(|_| format!("invalid URI `{raw_url}`"))?;
    if uri.scheme_str() != Some("https") {
        return Err("only https:// URLs are allowed".to_string());
    }
    let Some(host) = uri.host() else {
        return Err("URL missing host".to_string());
    };
    let lower = host.to_ascii_lowercase();
    if lower.parse::<IpAddr>().is_ok() || lower == "localhost" {
        return Err(format!("raw IP or localhost forbidden: `{lower}`"));
    }
    if !allow_domains.iter().any(|allowed| allowed == &lower) {
        return Err(format!("domain `{lower}` not in manifest.allow_domains"));
    }
    Ok(())
}

/// Returns the process-wide shared SSRF-safe `ureq::Agent` (connection-pooled + TLS verifier cached).
pub(crate) fn shared_ssrf_safe_agent() -> &'static ureq::Agent {
    static SHARED_AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    SHARED_AGENT.get_or_init(build_ssrf_safe_agent)
}

/// Constructs a hardened `ureq::Agent` enforcing HTTPS-only, platform TLS verification,
/// zero redirects, global timeout, and SSRF IP deny resolution.
pub(crate) fn build_ssrf_safe_agent() -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    let cfg = Config::builder()
        .https_only(true)
        .tls_config(tls)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(HTTP_TIMEOUT_SECS)))
        .build();
    ureq::Agent::with_parts(cfg, DefaultConnector::default(), SsrfSafeResolver::from_env())
}

fn run_net_worker(
    rx: Arc<Mutex<mpsc::Receiver<FetchJob>>>,
    shutdown: Arc<AtomicBool>,
    cache: Arc<RwLock<SwrCacheState>>,
    access_clock: Arc<AtomicU64>,
    in_flight: Arc<Mutex<InFlightMap>>,
    on_complete: Arc<dyn Fn(u64) + Send + Sync>,
    fetcher: FetchFn,
) {
    while !shutdown.load(Ordering::Acquire) {
        let recv_res = rx.lock().ok().map(|guard| guard.recv());
        let Some(Ok(job)) = recv_res else {
            break;
        };
        if shutdown.load(Ordering::Acquire) {
            break;
        }
        let outcome = fetcher(&job.url);
        let now = Instant::now();
        if let Ok(mut state) = cache.write() {
            let tick = access_clock.fetch_add(1, Ordering::Relaxed);
            match outcome {
                Ok(body_json) => {
                    state.insert_body(job.url.clone(), Arc::from(body_json), now, tick);
                }
                Err(err_msg) => {
                    let retry_until = now + ERROR_RETRY_BACKOFF;
                    state.record_error(job.url.clone(), err_msg, now, retry_until, tick);
                }
            }
        }
        let mut waiters = Vec::new();
        if let Ok(mut inflight) = in_flight.lock()
            && let Some((_, registered)) = inflight.remove(&job.url)
        {
            waiters = registered;
        }
        if !shutdown.load(Ordering::Acquire) {
            for id in waiters {
                on_complete(id);
            }
        }
    }
}

pub(crate) fn execute_https_json_fetch(agent: &ureq::Agent, url: &str) -> Result<String, String> {
    let resp = agent
        .get(url)
        .call()
        .map_err(|e| format!("HTTPS fetch error: {e}"))?;
    let mut reader = resp.into_body().into_reader().take((MAX_RESPONSE_BYTES + 1) as u64);
    let mut buf = Vec::with_capacity(8192);
    reader
        .read_to_end(&mut buf)
        .map_err(|e| format!("response read error: {e}"))?;
    if buf.len() > MAX_RESPONSE_BYTES {
        return Err(format!("response exceeded {MAX_RESPONSE_BYTES} byte limit"));
    }
    let text = String::from_utf8(buf).map_err(|_| "response was not UTF-8".to_string())?;
    serde_json::from_str::<serde::de::IgnoredAny>(&text)
        .map_err(|e| format!("invalid JSON payload: {e}"))?;
    Ok(text)
}

/// Installs `::host::net::get_json_cached(url, ttl_secs)` returning non-blocking SWR metadata.
pub fn install_net_module(
    ctx: &mut rune_script::Context,
    exec_slot: HostExecSlot,
) -> Result<(), ContextError> {
    let mut m = Module::with_crate_item("host", ["net"])?;
    m.function("get_json_cached", move |url: &str, ttl_secs: i64| -> VmResult<Object> {
        let Some(host) = current_exec_ctx(&exec_slot) else {
            return VmResult::Ok(Object::new());
        };
        if let Err(err) = host.require_permission("net.http") {
            return VmResult::Err(VmError::panic(err));
        }
        let (status, body, err) = host.net_service.get_json_arc_for_instance(
            host.instance_id,
            url,
            ttl_secs.max(5) as u64,
            &host.manifest.allow_domains,
        );
        let mut obj = Object::new();
        let _ = obj.insert("status".try_into().unwrap(), status.to_value().unwrap());
        let data_str = body.as_ref().map_or("", |(_, b)| b.as_ref());
        let _ = obj.insert("data_json".try_into().unwrap(), data_str.to_value().unwrap());
        let err_str = err.as_deref().unwrap_or("");
        let _ = obj.insert("error".try_into().unwrap(), err_str.to_value().unwrap());
        VmResult::Ok(obj)
    })
    .build()?;
    ctx.install(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn swr_error_never_pollutes_fresh_and_multi_instance_waiters_all_wake() {
        let woke_ids = Arc::new(Mutex::new(Vec::new()));
        let woke_cb = Arc::clone(&woke_ids);
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_f = Arc::clone(&calls);

        let svc = SwrNetService::start_with_fetcher(
            Arc::new(move |id| {
                woke_cb.lock().unwrap().push(id);
            }),
            Arc::new(move |url| {
                calls_f.fetch_add(1, Ordering::SeqCst);
                thread::sleep(Duration::from_millis(35));
                if url.contains("fail") {
                    Err("simulated network outage".to_string())
                } else {
                    Ok(r#"{"temp":21}"#.to_string())
                }
            }),
        );

        let allow = vec!["api.open-meteo.com".to_string()];
        let fail_url = "https://api.open-meteo.com/v1/fail";
        let (st0, body0, _) = svc.get_json_for_instance(11, fail_url, 60, &allow);
        assert_eq!(st0, "loading");
        assert!(body0.is_none());

        thread::sleep(Duration::from_millis(90));
        let (st_err, body_err, err_msg) = svc.get_json_for_instance(11, fail_url, 60, &allow);
        assert_eq!(st_err, "error");
        assert!(body_err.is_none());
        assert!(err_msg.as_deref().unwrap_or("").contains("simulated network outage"));
        // Retry backoff prevents immediate duplicate re-enqueue storm within 8s.
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Two instances concurrently requesting the same cold URL must deduplicate to 1 fetch and wake BOTH.
        let ok_url = "https://api.open-meteo.com/v1/forecast";
        woke_ids.lock().unwrap().clear();
        let (s_a, _, _) = svc.get_json_for_instance(101, ok_url, 60, &allow);
        let (s_b, _, _) = svc.get_json_for_instance(202, ok_url, 60, &allow);
        assert_eq!(s_a, "loading");
        assert_eq!(s_b, "loading");

        thread::sleep(Duration::from_millis(90));
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        let woken = woke_ids.lock().unwrap().clone();
        assert!(woken.contains(&101) && woken.contains(&202), "woken={woken:?}");

        let (s_fresh, body_fresh, _) = svc.get_json_for_instance(101, ok_url, 60, &allow);
        assert_eq!(s_fresh, "fresh");
        assert_eq!(body_fresh.as_deref(), Some(r#"{"temp":21}"#));

        svc.shutdown();
    }
}
