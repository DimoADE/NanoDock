//! WebDAV filesystem client built on `ureq`, `roxmltree`, `base64`, and `percent-encoding`.
//!
//! Security guarantees:
//! - Enforces HTTPS by default; rejects non-loopback HTTP plaintext unless `allow_insecure_plaintext`.
//! - Executes redirects manually (`max_redirects(0)`) and **strips `Authorization`** whenever a
//!   redirect crosses scheme, host, or port boundaries.
//! - Rejects `https -> http` redirect downgrades unless loopback or `allow_insecure_plaintext`.

use std::io::{self, Read};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use percent_encoding::{AsciiSet, CONTROLS, percent_decode_str, utf8_percent_encode};
use time::OffsetDateTime;
use time::format_description::well_known::{Rfc2822, Rfc3339};
use ureq::config::Config;
use ureq::http::{Method, Request, Response, Uri};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::model::{
    FileEntry, RemoteConnectionProfile, RemoteProtocol, RemoteUri, normalize_remote_path,
};

use super::RemoteFilesystem;
use super::store::{
    RemoteCredentialStore, ensure_transport_security, is_loopback_host, remote_file_entry,
};

const WEBDAV_TIMEOUT_SECS: u64 = 20;
const MAX_WEBDAV_REDIRECTS: usize = 5;
const MAX_PROPFIND_XML_BYTES: usize = 16 * 1024 * 1024;
const PROPFIND_BODY: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"utf-8\"?>",
    "<D:propfind xmlns:D=\"DAV:\"><D:prop>",
    "<D:displayname/><D:resourcetype/><D:getcontentlength/><D:getlastmodified/>",
    "</D:prop></D:propfind>"
);

const PATH_SEGMENT_ENCODE_SET: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'`')
    .add(b'{')
    .add(b'}')
    .add(b'+');

/// Normalized HTTP(S) origin `(scheme, host, port)` used for cross-host redirect checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebDavOrigin {
    pub scheme: String,
    pub host: String,
    pub port: u16,
}

/// Parses `url` into its normalized [`WebDavOrigin`].
pub fn parse_url_origin(url: &str) -> io::Result<WebDavOrigin> {
    let uri: Uri = url
        .trim()
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, format!("invalid URL: {url}")))?;
    let scheme = uri
        .scheme_str()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "URL missing scheme"))?
        .to_ascii_lowercase();
    let host = uri
        .host()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "URL missing host"))?
        .to_ascii_lowercase();
    let default_port = match scheme.as_str() {
        "https" => 443,
        "http" => 80,
        other => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("unsupported WebDAV scheme '{other}'"),
            ));
        }
    };
    let port = uri.port_u16().unwrap_or(default_port);
    Ok(WebDavOrigin { scheme, host, port })
}

/// Returns `true` ONLY when `target` shares the exact same scheme, lowercase host, and port as
/// `origin`. Cross-origin redirects MUST strip the `Authorization` header.
#[must_use]
pub fn should_forward_auth_header(origin: &WebDavOrigin, target: &WebDavOrigin) -> bool {
    origin.scheme == target.scheme
        && origin.host.eq_ignore_ascii_case(&target.host)
        && origin.port == target.port
}

/// Resolves an HTTP `Location` header relative to `current_url`.
pub fn resolve_redirect_url(current_url: &str, location: &str) -> io::Result<String> {
    let loc = location.trim();
    if loc.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "redirect response contained empty Location header",
        ));
    }
    if loc.get(..8).is_some_and(|p| p.eq_ignore_ascii_case("https://"))
        || loc.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("http://"))
    {
        return Ok(loc.to_owned());
    }
    let origin = parse_url_origin(current_url)?;
    if let Some(rest) = loc.strip_prefix("//") {
        return Ok(format!("{}:{rest}", origin.scheme));
    }
    let authority = format_authority(&origin.scheme, &origin.host, origin.port);
    if loc.starts_with('/') {
        return Ok(format!("{}://{authority}{loc}", origin.scheme));
    }
    let uri: Uri = current_url
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid current URL"))?;
    let base_path = uri.path();
    let parent = match base_path.rsplit_once('/') {
        Some((head, _)) => head,
        None => "",
    };
    Ok(format!("{}://{authority}{parent}/{loc}", origin.scheme))
}

/// Percent-encodes each path segment while preserving `/` delimiters.
#[must_use]
pub fn encode_webdav_path(path: &str) -> String {
    let norm = normalize_remote_path(path);
    if norm == "/" {
        return "/".to_owned();
    }
    let encoded: Vec<String> = norm
        .trim_start_matches('/')
        .split('/')
        .map(|seg| utf8_percent_encode(seg, PATH_SEGMENT_ENCODE_SET).to_string())
        .collect();
    format!("/{}", encoded.join("/"))
}

/// Builds an HTTP Basic `Authorization` header value (`Basic <base64>`).
#[must_use]
pub fn build_basic_auth_header(username: &str, password: &str) -> String {
    let raw = format!("{username}:{password}");
    format!("Basic {}", BASE64_STANDARD.encode(raw.as_bytes()))
}

/// WebDAV client implementing [`RemoteFilesystem`].
#[derive(Debug, Clone)]
pub struct WebDavClient {
    timeout: Duration,
}

impl Default for WebDavClient {
    fn default() -> Self {
        Self::new()
    }
}

impl WebDavClient {
    /// Creates a WebDAV client with the default 20-second request timeout.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            timeout: Duration::from_secs(WEBDAV_TIMEOUT_SECS),
        }
    }

    /// Creates a WebDAV client with a custom per-request timeout.
    #[must_use]
    pub const fn with_timeout(timeout: Duration) -> Self {
        Self { timeout }
    }

    fn build_agent(&self, allow_http: bool, bypass_proxy: bool) -> ureq::Agent {
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let mut builder = Config::builder()
            .https_only(!allow_http)
            .allow_non_standard_methods(true)
            .tls_config(tls)
            .timeout_global(Some(self.timeout))
            .http_status_as_error(false)
            .max_redirects(0);
        if bypass_proxy {
            builder = builder.proxy(None);
        }
        builder.build().into()
    }

    fn build_target_url(
        &self,
        profile: &RemoteConnectionProfile,
        remote_path: &str,
        trailing_slash: bool,
    ) -> io::Result<(String, bool)> {
        let use_http =
            profile.port == 80 || (profile.allow_insecure_plaintext && profile.port != 443);
        let encrypted = !use_http;
        ensure_transport_security(profile, encrypted)?;

        let scheme = if use_http { "http" } else { "https" };
        let port = if profile.port == 0 {
            if use_http { 80 } else { 443 }
        } else {
            profile.port
        };
        let authority = format_authority(scheme, &profile.host, port);
        let mut encoded_path = encode_webdav_path(remote_path);
        if trailing_slash && !encoded_path.ends_with('/') {
            encoded_path.push('/');
        }
        Ok((format!("{scheme}://{authority}{encoded_path}"), use_http))
    }

    #[allow(clippy::too_many_arguments)]
    fn execute_with_safe_redirects(
        &self,
        method: &str,
        initial_url: &str,
        allow_http: bool,
        profile: &RemoteConnectionProfile,
        auth_header: Option<&str>,
        extra_headers: &[(&str, &str)],
        body: Option<&[u8]>,
    ) -> io::Result<Response<ureq::Body>> {
        let bypass_proxy = super::store::is_loopback_host(&profile.host);
        let agent = self.build_agent(allow_http, bypass_proxy);
        let initial_origin = parse_url_origin(initial_url)?;
        let mut current_url = initial_url.to_owned();
        let mut current_method = method.to_owned();
        let mut include_auth = auth_header.is_some();

        for hop in 0..=MAX_WEBDAV_REDIRECTS {
            let http_method = Method::from_bytes(current_method.as_bytes()).map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("invalid WebDAV HTTP method '{current_method}'"),
                )
            })?;
            let mut req_builder = Request::builder()
                .method(http_method)
                .uri(&current_url)
                .header("User-Agent", concat!("NanoFiles/", env!("CARGO_PKG_VERSION")));
            if include_auth && let Some(auth) = auth_header {
                req_builder = req_builder.header("Authorization", auth);
            }
            for &(k, v) in extra_headers {
                req_builder = req_builder.header(k, v);
            }

            let resp = match body {
                Some(bytes) => {
                    let req = req_builder
                        .body(bytes)
                        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e.to_string()))?;
                    agent.run(req)
                }
                None => {
                    let req = req_builder
                        .body(())
                        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e.to_string()))?;
                    agent.run(req)
                }
            }
            .map_err(|e| io::Error::other(format!("WebDAV {current_method} failed: {e}")))?;

            let status = resp.status().as_u16();
            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                if hop >= MAX_WEBDAV_REDIRECTS {
                    return Err(io::Error::other("WebDAV exceeded maximum redirect limit"));
                }
                let loc = resp
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidData,
                            "WebDAV redirect missing Location header",
                        )
                    })?;
                let next_url = resolve_redirect_url(&current_url, loc)?;
                let next_origin = parse_url_origin(&next_url)?;
                if initial_origin.scheme == "https"
                    && next_origin.scheme == "http"
                    && !profile.allow_insecure_plaintext
                    && !is_loopback_host(&next_origin.host)
                {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "refused WebDAV HTTPS-to-HTTP redirect downgrade",
                    ));
                }
                if !should_forward_auth_header(&initial_origin, &next_origin) {
                    include_auth = false;
                }
                if status == 303 {
                    current_method = "GET".to_owned();
                }
                current_url = next_url;
                continue;
            }

            return Ok(resp);
        }

        Err(io::Error::other("WebDAV redirect loop exhausted"))
    }

    fn resolve_auth_header(
        profile: &RemoteConnectionProfile,
        credentials: &dyn RemoteCredentialStore,
    ) -> io::Result<Option<String>> {
        if profile.username.is_empty() {
            return Ok(None);
        }
        let secret = credentials.load_secret(&profile.id)?;
        let password = secret.as_ref().map_or("", |s| s.as_str());
        Ok(Some(build_basic_auth_header(&profile.username, password)))
    }
}

impl RemoteFilesystem for WebDavClient {
    fn protocol(&self) -> RemoteProtocol {
        RemoteProtocol::WebDav
    }

    fn list_dir(
        &self,
        uri: &RemoteUri,
        profile: &RemoteConnectionProfile,
        credentials: &dyn RemoteCredentialStore,
    ) -> io::Result<Vec<FileEntry>> {
        let (url, allow_http) = self.build_target_url(profile, &uri.path, true)?;
        let auth = Self::resolve_auth_header(profile, credentials)?;
        let resp = self.execute_with_safe_redirects(
            "PROPFIND",
            &url,
            allow_http,
            profile,
            auth.as_deref(),
            &[
                ("Depth", "1"),
                ("Content-Type", "application/xml; charset=utf-8"),
            ],
            Some(PROPFIND_BODY.as_bytes()),
        )?;
        let status = resp.status().as_u16();
        if status != 207 && !(200..300).contains(&status) {
            return Err(map_http_status_error("PROPFIND", status));
        }
        let xml = read_body_limited(resp, MAX_PROPFIND_XML_BYTES)?;
        let xml_text = String::from_utf8(xml).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidData, "WebDAV PROPFIND XML is not UTF-8")
        })?;
        parse_propfind_xml(&xml_text, uri)
    }

    fn read_bytes(
        &self,
        uri: &RemoteUri,
        profile: &RemoteConnectionProfile,
        credentials: &dyn RemoteCredentialStore,
        max_bytes: usize,
    ) -> io::Result<Vec<u8>> {
        let (url, allow_http) = self.build_target_url(profile, &uri.path, false)?;
        let auth = Self::resolve_auth_header(profile, credentials)?;
        let resp = self.execute_with_safe_redirects(
            "GET",
            &url,
            allow_http,
            profile,
            auth.as_deref(),
            &[],
            None,
        )?;
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(map_http_status_error("GET", status));
        }
        read_body_limited(resp, max_bytes)
    }

    fn write_bytes(
        &self,
        uri: &RemoteUri,
        profile: &RemoteConnectionProfile,
        credentials: &dyn RemoteCredentialStore,
        data: &[u8],
    ) -> io::Result<()> {
        let (url, allow_http) = self.build_target_url(profile, &uri.path, false)?;
        let auth = Self::resolve_auth_header(profile, credentials)?;
        let resp = self.execute_with_safe_redirects(
            "PUT",
            &url,
            allow_http,
            profile,
            auth.as_deref(),
            &[("Content-Type", "application/octet-stream")],
            Some(data),
        )?;
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(map_http_status_error("PUT", status));
        }
        Ok(())
    }

    fn create_dir(
        &self,
        uri: &RemoteUri,
        profile: &RemoteConnectionProfile,
        credentials: &dyn RemoteCredentialStore,
    ) -> io::Result<()> {
        let (url, allow_http) = self.build_target_url(profile, &uri.path, true)?;
        let auth = Self::resolve_auth_header(profile, credentials)?;
        let resp = self.execute_with_safe_redirects(
            "MKCOL",
            &url,
            allow_http,
            profile,
            auth.as_deref(),
            &[],
            None,
        )?;
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(map_http_status_error("MKCOL", status));
        }
        Ok(())
    }

    fn remove(
        &self,
        uri: &RemoteUri,
        is_dir: bool,
        profile: &RemoteConnectionProfile,
        credentials: &dyn RemoteCredentialStore,
    ) -> io::Result<()> {
        let (url, allow_http) = self.build_target_url(profile, &uri.path, is_dir)?;
        let auth = Self::resolve_auth_header(profile, credentials)?;
        let resp = self.execute_with_safe_redirects(
            "DELETE",
            &url,
            allow_http,
            profile,
            auth.as_deref(),
            &[],
            None,
        )?;
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(map_http_status_error("DELETE", status));
        }
        Ok(())
    }

    fn rename(
        &self,
        from: &RemoteUri,
        to: &RemoteUri,
        profile: &RemoteConnectionProfile,
        credentials: &dyn RemoteCredentialStore,
    ) -> io::Result<()> {
        let (src_url, allow_http) = self.build_target_url(profile, &from.path, false)?;
        let (dst_url, _) = self.build_target_url(profile, &to.path, false)?;
        let auth = Self::resolve_auth_header(profile, credentials)?;
        let resp = self.execute_with_safe_redirects(
            "MOVE",
            &src_url,
            allow_http,
            profile,
            auth.as_deref(),
            &[("Destination", dst_url.as_str()), ("Overwrite", "T")],
            None,
        )?;
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(map_http_status_error("MOVE", status));
        }
        Ok(())
    }
}

/// Parses a WebDAV `207 Multi-Status` XML body into child [`FileEntry`] records relative to `base_uri`.
pub fn parse_propfind_xml(xml: &str, base_uri: &RemoteUri) -> io::Result<Vec<FileEntry>> {
    let doc = roxmltree::Document::parse(xml).map_err(|err| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid WebDAV PROPFIND XML: {err}"),
        )
    })?;
    let base_norm = normalize_remote_path(&base_uri.path);
    let mut entries = Vec::new();

    for response in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case("response"))
    {
        let Some(href_raw) = response
            .children()
            .find(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case("href"))
            .and_then(|n| n.text())
        else {
            continue;
        };
        let decoded_path = decode_href_path(href_raw);
        let norm_href = normalize_remote_path(&decoded_path);
        if norm_href == base_norm {
            continue;
        }

        let props = extract_ok_prop_node(response);
        let mut is_dir = href_raw.trim().ends_with('/');
        let mut display_name: Option<String> = None;
        let mut size_bytes: Option<u64> = None;
        let mut modified_unix_secs: i64 = 0;

        if let Some(prop_node) = props {
            for child in prop_node.children().filter(|n| n.is_element()) {
                match child.tag_name().name().to_ascii_lowercase().as_str() {
                    "resourcetype" => {
                        if child.children().any(|c| {
                            c.is_element()
                                && c.tag_name().name().eq_ignore_ascii_case("collection")
                        }) {
                            is_dir = true;
                        }
                    }
                    "displayname" => {
                        if let Some(txt) = child.text().map(str::trim).filter(|s| !s.is_empty()) {
                            display_name = Some(txt.to_owned());
                        }
                    }
                    "getcontentlength" => {
                        if let Some(val) = child.text().and_then(|t| t.trim().parse::<u64>().ok()) {
                            size_bytes = Some(val);
                        }
                    }
                    "getlastmodified" => {
                        if let Some(ts) = child.text().and_then(parse_http_timestamp) {
                            modified_unix_secs = ts;
                        }
                    }
                    _ => {}
                }
            }
        }

        let segment_name = norm_href
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        let Some(name) = segment_name.or(display_name) else {
            continue;
        };
        entries.push(remote_file_entry(
            base_uri,
            name,
            is_dir,
            if is_dir { None } else { size_bytes },
            modified_unix_secs,
        ));
    }

    Ok(entries)
}

fn extract_ok_prop_node<'a, 'input>(
    response: roxmltree::Node<'a, 'input>,
) -> Option<roxmltree::Node<'a, 'input>> {
    let mut fallback = None;
    for propstat in response
        .children()
        .filter(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case("propstat"))
    {
        let prop = propstat
            .children()
            .find(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case("prop"));
        let status_ok = propstat
            .children()
            .find(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case("status"))
            .and_then(|n| n.text())
            .is_none_or(|s| s.contains(" 200 "));
        if status_ok && prop.is_some() {
            return prop;
        }
        if fallback.is_none() {
            fallback = prop;
        }
    }
    fallback
}

fn decode_href_path(raw: &str) -> String {
    let trimmed = raw.trim();
    let path_only = if trimmed.contains("://") {
        trimmed
            .parse::<Uri>()
            .ok()
            .map_or_else(|| trimmed.to_owned(), |u| u.path().to_owned())
    } else {
        trimmed.split('?').next().unwrap_or(trimmed).to_owned()
    };
    percent_decode_str(&path_only)
        .decode_utf8_lossy()
        .into_owned()
}

fn parse_http_timestamp(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    OffsetDateTime::parse(trimmed, &Rfc2822)
        .or_else(|_| OffsetDateTime::parse(trimmed, &Rfc3339))
        .ok()
        .map(OffsetDateTime::unix_timestamp)
}

fn format_authority(scheme: &str, host: &str, port: u16) -> String {
    let host_part = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_owned()
    };
    let is_default = (scheme == "https" && port == 443) || (scheme == "http" && port == 80);
    if is_default {
        host_part
    } else {
        format!("{host_part}:{port}")
    }
}

fn read_body_limited(resp: Response<ureq::Body>, max_bytes: usize) -> io::Result<Vec<u8>> {
    let limit = max_bytes.saturating_add(1) as u64;
    let mut buf = Vec::new();
    resp.into_body()
        .into_reader()
        .take(limit)
        .read_to_end(&mut buf)?;
    if buf.len() > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("WebDAV response exceeded safety cap of {max_bytes} bytes"),
        ));
    }
    Ok(buf)
}

fn map_http_status_error(method: &str, status: u16) -> io::Error {
    let kind = match status {
        401 | 403 => io::ErrorKind::PermissionDenied,
        404 => io::ErrorKind::NotFound,
        405 | 409 => io::ErrorKind::AlreadyExists,
        _ => io::ErrorKind::Other,
    };
    io::Error::new(kind, format!("WebDAV {method} returned HTTP {status}"))
}
