//! Unified platform TLS HTTP agent builder, SSRF IP guard (with `Ipv6Addr::to_ipv4_mapped`),
//! and safe cross-origin redirect header/downgrade verification helpers.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};
use std::time::Duration;

/// Returns `true` when `ip` targets loopback, link-local, RFC1918 private, CGNAT, multicast,
/// unspecified, or IPv4-mapped IPv6 (`::ffff:127.0.0.1` etc.) non-public addresses.
pub fn is_ssrf_blocked_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_ssrf_blocked_ipv4(v4),
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_ssrf_blocked_ipv4(mapped);
            }
            if let Some(compat) = v6.to_ipv4() {
                return is_ssrf_blocked_ipv4(compat);
            }
            is_ssrf_blocked_ipv6(v6)
        }
    }
}

fn is_ssrf_blocked_ipv4(v4: Ipv4Addr) -> bool {
    let [a, b, ..] = v4.octets();
    v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_broadcast()
        || v4.is_multicast()
        || v4.is_unspecified()
        || v4.is_documentation()
        || (a == 100 && (64..=127).contains(&b)) // RFC 6598 CGNAT 100.64.0.0/10
        || a == 0
}

fn is_ssrf_blocked_ipv6(v6: Ipv6Addr) -> bool {
    let seg0 = v6.segments()[0];
    v6.is_loopback()
        || v6.is_unspecified()
        || v6.is_multicast()
        || (seg0 & 0xfe00) == 0xfc00 // fc00::/7 Unique Local
        || (seg0 & 0xffc0) == 0xfe80 // fe80::/10 Link-Local
        || (seg0 & 0xffc0) == 0xfec0 // fec0::/10 Site-Local (deprecated)
}

/// Extracts `(scheme, host, port)` from an HTTP/HTTPS URL for SSRF and origin comparisons.
pub fn parse_http_origin(url: &str) -> Result<(String, String, u16), String> {
    let trimmed = url.trim();
    let (scheme, rest) = trimmed
        .split_once("://")
        .ok_or_else(|| "URL missing scheme (`http://` or `https://`)".to_owned())?;
    let scheme_lc = scheme.to_ascii_lowercase();
    if scheme_lc != "http" && scheme_lc != "https" {
        return Err(format!("unsupported URL scheme `{scheme}`"));
    }
    let default_port = if scheme_lc == "https" { 443 } else { 80 };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err("URL authority is empty or contains embedded userinfo".to_owned());
    }
    let (host, port) = if let Some(after_open) = authority.strip_prefix('[') {
        let (v6, tail) = after_open
            .split_once(']')
            .ok_or_else(|| "malformed IPv6 host literal".to_owned())?;
        let port = if let Some(p) = tail.strip_prefix(':') {
            p.parse::<u16>()
                .map_err(|_| format!("invalid URL port `{p}`"))?
        } else if tail.is_empty() {
            default_port
        } else {
            return Err("unexpected characters after IPv6 host".to_owned());
        };
        (v6.to_ascii_lowercase(), port)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        let port = p
            .parse::<u16>()
            .map_err(|_| format!("invalid URL port `{p}`"))?;
        (h.to_ascii_lowercase(), port)
    } else {
        (authority.to_ascii_lowercase(), default_port)
    };
    if host.is_empty() {
        return Err("URL host is empty".to_owned());
    }
    Ok((scheme_lc, host, port))
}

/// Returns `true` when two HTTP(S) URLs share the exact same `(scheme, host, port)` origin.
pub fn is_same_http_origin(a: &str, b: &str) -> bool {
    match (parse_http_origin(a), parse_http_origin(b)) {
        (Ok(oa), Ok(ob)) => oa == ob,
        _ => false,
    }
}

/// Validates a redirect hop from `from_url` to `to_url`:
/// - rejects HTTPS → HTTP protocol downgrade;
/// - reports whether `Authorization` / credential headers must be stripped (cross-origin).
pub fn validate_redirect_hop(
    from_url: &str,
    to_url: &str,
    check_ssrf: bool,
) -> Result<bool, String> {
    let (from_scheme, from_host, from_port) = parse_http_origin(from_url)?;
    let (to_scheme, to_host, to_port) = parse_http_origin(to_url)?;
    if from_scheme == "https" && to_scheme != "https" {
        return Err("refusing HTTPS-to-HTTP redirect downgrade".to_owned());
    }
    if check_ssrf {
        validate_url_ssrf(to_url)?;
    }
    let same_origin = from_scheme == to_scheme && from_host == to_host && from_port == to_port;
    Ok(same_origin)
}

/// Resolves `url`'s host and rejects any literal or DNS-resolved IP blocked by
/// [`is_ssrf_blocked_ip`] (including IPv4-mapped IPv6 addresses).
pub fn validate_url_ssrf(url: &str) -> Result<(), String> {
    let (_scheme, host, port) = parse_http_origin(url)?;
    if host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local") {
        return Err(format!("SSRF blocked local hostname `{host}`"));
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        if is_ssrf_blocked_ip(ip) {
            return Err(format!("SSRF blocked target IP `{ip}`"));
        }
        return Ok(());
    }
    let addrs = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|e| format!("DNS resolution failed for `{host}`: {e}"))?;
    let mut saw_any = false;
    for addr in addrs {
        saw_any = true;
        if is_ssrf_blocked_ip(addr.ip()) {
            return Err(format!("SSRF blocked resolved IP `{}` for `{host}`", addr.ip()));
        }
    }
    if !saw_any {
        return Err(format!("DNS returned zero addresses for `{host}`"));
    }
    Ok(())
}

/// Builds a hardened `ureq::Agent` using the Windows platform TLS verifier with redirects disabled
/// (`max_redirects(0)`) so callers always perform per-hop origin & SSRF validation.
pub fn build_platform_tls_agent(timeout: Duration) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    ureq::config::Config::builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_global(Some(timeout))
        .build()
        .into()
}
