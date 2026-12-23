//! CalDAV service discovery (`PROPFIND` -> `/.well-known/caldav` -> `current-user-principal`
//! -> `calendar-home-set` -> VEVENT calendar collections), HTTP Digest challenge retry,
//! and `REPORT calendar-query` with automatic `REPORT calendar-multiget` fallback.

use std::collections::{HashSet, VecDeque};
use std::io::Read;

use shell_island_core::{CalendarEvent, CalendarProviderKind};

use crate::caldav::{
    CalendarAccountConfig, CalendarAuthKind, build_auth_header, build_caldav_report_xml,
    parse_caldav_multistatus_xml, provider_guide,
};
use crate::digest::{DigestChallenge, DigestError, offers_basic, parse_digest_challenge};
use crate::ics::{IcsParseOptions, merge_and_dedup_events, parse_ics_events};

const MAX_CALDAV_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
const MAX_DISCOVERY_STEPS: usize = 8;
const MAX_CALENDAR_COLLECTIONS: usize = 12;
const MAX_REDIRECTS: usize = 3;

const PROPFIND_DISCOVERY_BODY: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:prop>
    <d:resourcetype/>
    <d:displayname/>
    <d:current-user-principal/>
    <c:calendar-home-set/>
    <c:supported-calendar-component-set/>
  </d:prop>
</d:propfind>"#;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ParsedUrl {
    scheme: String,
    host: String,
    port: Option<u16>,
    path: String,
    query: Option<String>,
}

impl ParsedUrl {
    pub(crate) fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        let no_frag = trimmed.split('#').next().unwrap_or(trimmed);
        let uri: ureq::http::Uri = no_frag
            .parse()
            .map_err(|_| "日历服务器地址无效".to_owned())?;
        let scheme = uri
            .scheme_str()
            .ok_or_else(|| "日历服务器地址缺少协议头".to_owned())?
            .to_ascii_lowercase();
        let authority = uri
            .authority()
            .ok_or_else(|| "日历服务器地址缺少主机名".to_owned())?;
        if authority.as_str().contains('@') {
            return Err("日历返回了不可信地址（包含内嵌凭据）".to_owned());
        }
        let host = authority.host().to_ascii_lowercase();
        if host.is_empty() {
            return Err("日历服务器主机名不能为空".to_owned());
        }
        let port = authority.port_u16();
        let path = if uri.path().is_empty() {
            "/".to_owned()
        } else {
            uri.path().to_owned()
        };
        let query = uri.query().map(str::to_owned);
        Ok(Self {
            scheme,
            host,
            port,
            path,
            query,
        })
    }

    pub(crate) fn origin(&self) -> String {
        let default_port = match self.scheme.as_str() {
            "https" => Some(443),
            "http" => Some(80),
            _ => None,
        };
        if self.port.is_none() || self.port == default_port {
            format!("{}://{}", self.scheme, self.host)
        } else {
            format!("{}://{}:{}", self.scheme, self.host, self.port.unwrap_or(0))
        }
    }

    pub(crate) fn is_loopback(&self) -> bool {
        let bare = self.host.trim_start_matches('[').trim_end_matches(']');
        bare == "localhost"
            || bare
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    }

    pub(crate) fn path_and_query(&self) -> String {
        match &self.query {
            Some(q) if !q.is_empty() => format!("{}?{q}", self.path),
            _ => self.path.clone(),
        }
    }

    pub(crate) fn as_url_string(&self) -> String {
        format!("{}{}", self.origin(), self.path_and_query())
    }

    pub(crate) fn join(&self, raw_ref: &str) -> Result<Self, String> {
        let href = raw_ref.trim();
        let no_frag = href.split('#').next().unwrap_or(href);
        if no_frag.is_empty() {
            return Ok(self.clone());
        }
        if no_frag.contains("://") {
            return Self::parse(no_frag);
        }
        if let Some(rest) = no_frag.strip_prefix("//") {
            return Self::parse(&format!("{}:{rest}", self.scheme));
        }
        let (rel_path, rel_query) = match no_frag.split_once('?') {
            Some((p, q)) => (p, Some(q.to_owned())),
            None => (no_frag, None),
        };
        let merged_path = if rel_path.is_empty() {
            self.path.clone()
        } else if rel_path.starts_with('/') {
            normalize_dot_segments(rel_path)
        } else {
            let dir = match self.path.rfind('/') {
                Some(idx) => &self.path[..=idx],
                None => "/",
            };
            normalize_dot_segments(&format!("{dir}{rel_path}"))
        };
        Ok(Self {
            scheme: self.scheme.clone(),
            host: self.host.clone(),
            port: self.port,
            path: merged_path,
            query: rel_query,
        })
    }

    fn with_trailing_slash(&self) -> Self {
        let mut copy = self.clone();
        if !copy.path.ends_with('/') {
            copy.path.push('/');
        }
        copy
    }
}

fn normalize_dot_segments(path: &str) -> String {
    let trailing_slash = path.ends_with('/') || path.ends_with("/.") || path.ends_with("/..");
    let mut stack: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                stack.pop();
            }
            other => stack.push(other),
        }
    }
    let mut out = format!("/{}", stack.join("/"));
    if trailing_slash && !out.ends_with('/') {
        out.push('/');
    }
    out
}

fn same_service(provider: CalendarProviderKind, target: &ParsedUrl, base: &ParsedUrl) -> bool {
    if target.origin() == base.origin() {
        return true;
    }
    provider == CalendarProviderKind::ICloud
        && target.scheme == "https"
        && target.port.is_none()
        && target.host.ends_with(".icloud.com")
}

#[derive(Clone, Debug)]
struct DavError {
    status: Option<u16>,
    request_url: Option<String>,
    auth_issue: bool,
    message: String,
}

impl DavError {
    fn text(msg: impl Into<String>) -> Self {
        Self {
            status: None,
            request_url: None,
            auth_issue: false,
            message: msg.into(),
        }
    }

    fn status(provider: CalendarProviderKind, code: u16, url: &ParsedUrl) -> Self {
        let guide = provider_guide(provider);
        let message = match code {
            401 => format!("鉴权失败（HTTP 401），请检查凭据：{}", guide.credential_hint),
            403 => "日历服务器拒绝访问（HTTP 403），请检查同步地址与权限".to_owned(),
            404 => format!("未找到日历路径（HTTP 404）：{}", guide.default_endpoint_hint),
            405 => "当前地址不支持 CalDAV 请求（HTTP 405），请核对同步地址".to_owned(),
            429 => "日历请求过于频繁（HTTP 429），请稍后重试".to_owned(),
            500..=599 => format!("日历服务器错误（HTTP {code}），请稍后重试"),
            _ => format!("日历服务器返回 HTTP {code}"),
        };
        Self {
            status: Some(code),
            request_url: Some(url.as_url_string()),
            auth_issue: false,
            message,
        }
    }
}

struct DavClient<'a> {
    agent: &'a ureq::Agent,
    account: &'a CalendarAccountConfig,
    base: ParsedUrl,
    digest_origins: HashSet<String>,
}

impl<'a> DavClient<'a> {
    fn new(
        agent: &'a ureq::Agent,
        account: &'a CalendarAccountConfig,
        endpoint_url: &str,
    ) -> Result<Self, DavError> {
        let base = ParsedUrl::parse(endpoint_url).map_err(DavError::text)?;
        Ok(Self {
            agent,
            account,
            base,
            digest_origins: HashSet::new(),
        })
    }

    fn read_multistatus(
        &mut self,
        method: &str,
        url: &str,
        depth: &str,
        body: &str,
    ) -> Result<(String, ParsedUrl), DavError> {
        let (xml, final_url) = self.response(method, url, depth, body)?;
        let valid_root = roxmltree::Document::parse(&xml)
            .is_ok_and(|doc| doc.root_element().tag_name().name().eq_ignore_ascii_case("multistatus"));
        if !valid_root {
            return Err(DavError::text(
                "服务器未返回有效的 CalDAV multistatus 响应，请核对同步地址和登录方式",
            ));
        }
        Ok((xml, final_url))
    }

    fn response(
        &mut self,
        method: &str,
        url: &str,
        depth: &str,
        body: &str,
    ) -> Result<(String, ParsedUrl), DavError> {
        let mut target = ParsedUrl::parse(url).map_err(DavError::text)?;
        let allow_http = self.base.is_loopback();

        for attempt in 0..=MAX_REDIRECTS {
            if !same_service(self.account.provider, &target, &self.base)
                || !(target.scheme == "https" || (target.scheme == "http" && allow_http))
            {
                return Err(DavError::text("日历返回了不可信的重定向地址，已拒绝连接"));
            }

            let (status, location, text) = self.send_with_auth(method, &target, depth, body)?;
            if matches!(status, 301 | 302 | 303 | 307 | 308) && attempt < MAX_REDIRECTS {
                let loc = location
                    .ok_or_else(|| DavError::text("日历服务器重定向缺少 Location 头"))?;
                target = target.join(&loc).map_err(DavError::text)?;
                continue;
            }
            if status >= 300 {
                return Err(DavError::status(self.account.provider, status, &target));
            }
            return Ok((text, target));
        }
        Err(DavError::text("日历重定向次数过多"))
    }

    fn send_with_auth(
        &mut self,
        method: &str,
        target: &ParsedUrl,
        depth: &str,
        body: &str,
    ) -> Result<(u16, Option<String>, String), DavError> {
        let origin = target.origin();
        let known_digest = self.digest_origins.contains(&origin);
        let initial_auth = (!known_digest)
            .then(|| build_auth_header(&self.account.auth))
            .flatten();

        let first = self.raw_http(method, target, depth, body, initial_auth.as_deref())?;
        if first.status != 401 {
            return Ok((first.status, first.location, first.body));
        }

        let header_refs: Vec<&str> = first.www_authenticate.iter().map(String::as_str).collect();
        let (username, password) = match &self.account.auth {
            CalendarAuthKind::Basic { username, password } => {
                (username.as_str(), password.as_str())
            }
            _ => {
                return Err(DavError::status(self.account.provider, 401, target));
            }
        };

        let map_digest_err = |err: DigestError| DavError {
            status: Some(401),
            request_url: Some(target.as_url_string()),
            auth_issue: true,
            message: match err {
                DigestError::Malformed => {
                    "日历服务器返回的 Digest 认证质询格式无效（HTTP 401）".to_owned()
                }
                DigestError::Unsupported => {
                    "日历服务器要求的 Digest 认证参数暂不支持（HTTP 401）".to_owned()
                }
            },
        };

        let Some(mut challenge) = parse_digest_challenge(&header_refs).map_err(map_digest_err)?
        else {
            if offers_basic(&header_refs) && known_digest {
                let basic = build_auth_header(&self.account.auth);
                let retry = self.raw_http(method, target, depth, body, basic.as_deref())?;
                return Ok((retry.status, retry.location, retry.body));
            }
            return Err(DavError::status(self.account.provider, 401, target));
        };

        self.digest_origins.insert(origin);
        let req_target = target.path_and_query();
        let auth_header =
            authorize_digest(&mut challenge, username, password, method, &req_target, body)
                .map_err(map_digest_err)?;
        let mut reply = self.raw_http(method, target, depth, body, Some(&auth_header))?;

        if reply.status == 401 {
            let next_refs: Vec<&str> = reply.www_authenticate.iter().map(String::as_str).collect();
            if let Some(mut next_ch) =
                parse_digest_challenge(&next_refs).map_err(map_digest_err)?
                && next_ch.is_stale()
                && next_ch.nonce() != challenge.nonce()
            {
                let next_auth =
                    authorize_digest(&mut next_ch, username, password, method, &req_target, body)
                        .map_err(map_digest_err)?;
                reply = self.raw_http(method, target, depth, body, Some(&next_auth))?;
            }
        }

        if reply.status == 401 {
            return Err(DavError {
                auth_issue: true,
                ..DavError::status(self.account.provider, 401, target)
            });
        }
        Ok((reply.status, reply.location, reply.body))
    }

    fn raw_http(
        &self,
        method: &str,
        target: &ParsedUrl,
        depth: &str,
        body: &str,
        authorization: Option<&str>,
    ) -> Result<RawHttpReply, DavError> {
        let mut builder = ureq::http::Request::builder()
            .method(method)
            .uri(target.as_url_string())
            .header("Depth", depth)
            .header("Content-Type", "application/xml; charset=utf-8")
            .header("User-Agent", "NanoIsland-Daily/3.0 (ReadOnly-CalDAV)");
        if let Some(auth) = authorization {
            builder = builder.header("Authorization", auth);
        }
        let req = builder
            .body(body.to_owned())
            .map_err(|e| DavError::text(format!("构造 CalDAV {method} 请求失败: {e}")))?;

        let resp = self
            .agent
            .run(req)
            .map_err(|e| DavError::text(format_transport_error(&e)))?;
        let status = resp.status().as_u16();
        let location = resp
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let www_authenticate: Vec<String> = resp
            .headers()
            .get_all("www-authenticate")
            .iter()
            .filter_map(|v| v.to_str().ok().map(str::to_owned))
            .collect();

        let mut bytes = Vec::with_capacity(4096);
        resp.into_body()
            .into_reader()
            .take((MAX_CALDAV_RESPONSE_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|e| DavError::text(format!("读取 CalDAV 响应失败: {e}")))?;
        if bytes.len() > MAX_CALDAV_RESPONSE_BYTES {
            return Err(DavError::text("远端日历响应超过 4 MiB 安全上限"));
        }
        let text = String::from_utf8_lossy(&bytes).into_owned();
        Ok(RawHttpReply {
            status,
            location,
            www_authenticate,
            body: text,
        })
    }
}

struct RawHttpReply {
    status: u16,
    location: Option<String>,
    www_authenticate: Vec<String>,
    body: String,
}

fn authorize_digest(
    challenge: &mut DigestChallenge,
    username: &str,
    password: &str,
    method: &str,
    request_target: &str,
    body: &str,
) -> Result<String, DigestError> {
    challenge.authorization(username, password, method, request_target, body)
}

/// Discovers VEVENT-capable calendar collections and fetches all events in `[window_start, window_end]`.
pub fn fetch_caldav_account(
    agent: &ureq::Agent,
    account: &CalendarAccountConfig,
    endpoint_url: &str,
    opts: &IcsParseOptions,
) -> Result<Vec<CalendarEvent>, String> {
    let mut client = DavClient::new(agent, account, endpoint_url).map_err(|e| e.message)?;
    let collections = discover_calendars(&mut client).map_err(|e| e.message)?;
    if collections.is_empty() {
        return Err("未发现可读取的 CalDAV 日历集合，请检查同步地址与账号权限".to_owned());
    }

    let mut all_events = Vec::new();
    let mut any_ok = false;
    let mut first_error: Option<String> = None;

    for href in &collections {
        match fetch_collection(&mut client, href, opts) {
            Ok(events) => {
                any_ok = true;
                all_events.extend(events);
            }
            Err(err) => {
                first_error.get_or_insert(err.message);
            }
        }
    }

    if !any_ok {
        return Err(first_error.unwrap_or_else(|| "读取 CalDAV 日历集合失败".to_owned()));
    }
    Ok(merge_and_dedup_events(all_events))
}

fn discover_calendars(client: &mut DavClient<'_>) -> Result<Vec<String>, DavError> {
    let base = client.base.clone();
    let base_str = base.as_url_string();
    let is_root = base.path == "/" && base.query.is_none();
    let needs_slash = base.query.is_none() && !base.path.ends_with('/');

    let fallback_error = match discover_at(client, &base_str, "1") {
        Ok(Some(list)) => return Ok(list),
        Ok(None) => None,
        Err(err) => {
            let is_initial = err.request_url.as_deref() == Some(base_str.as_str());
            let retry_root_auth = is_root && err.auth_issue;
            let retry_slash = needs_slash && matches!(err.status, Some(400 | 401 | 403 | 404 | 405));
            if is_initial && (retry_root_auth || retry_slash) {
                Some(err)
            } else {
                return Err(err);
            }
        }
    };

    if needs_slash {
        let with_slash = base.with_trailing_slash().as_url_string();
        if let Some(list) = discover_at(client, &with_slash, "1")? {
            return Ok(list);
        }
    }

    if is_root {
        let well_known = base
            .join("/.well-known/caldav")
            .map_err(DavError::text)?
            .as_url_string();
        if let Some(list) = discover_at(client, &well_known, "0")? {
            return Ok(list);
        }
        if fallback_error.is_none() {
            let calendars_dir = base
                .join("/calendars/")
                .map_err(DavError::text)?
                .as_url_string();
            if let Some(list) = discover_at(client, &calendars_dir, "1")? {
                return Ok(list);
            }
        }
    }

    Err(fallback_error.unwrap_or_else(|| {
        DavError::text("没有找到可读取的日历集合，请确认账号已开启 CalDAV 同步")
    }))
}

fn discover_at(
    client: &mut DavClient<'_>,
    start_url: &str,
    initial_depth: &str,
) -> Result<Option<Vec<String>>, DavError> {
    let mut queue = VecDeque::from([(start_url.to_owned(), initial_depth.to_owned())]);
    let mut visited = HashSet::new();
    let mut found: Vec<String> = Vec::new();
    let mut first_error: Option<DavError> = None;

    for _ in 0..MAX_DISCOVERY_STEPS {
        let Some((next, depth)) = queue.pop_front() else {
            break;
        };
        if !visited.insert(next.clone()) {
            continue;
        }
        let (xml, final_url) = match client.response("PROPFIND", &next, &depth, PROPFIND_DISCOVERY_BODY)
        {
            Ok(res) => res,
            Err(err) => {
                let is_first = visited.len() == 1 && err.request_url.as_deref() == Some(start_url);
                let start_path = ParsedUrl::parse(start_url)
                    .map(|u| u.path)
                    .unwrap_or_default();
                let skippable = match start_path.as_str() {
                    "/" => matches!(err.status, Some(400 | 403 | 404 | 405)),
                    "/.well-known/caldav" => matches!(err.status, Some(404 | 405)),
                    _ => false,
                };
                if is_first && skippable {
                    return Ok(None);
                }
                if found.is_empty() && queue.is_empty() {
                    return Err(err);
                }
                first_error.get_or_insert(err);
                continue;
            }
        };
        visited.insert(final_url.as_url_string());

        for cal in extract_vevent_calendars(&xml, &final_url) {
            if !found.contains(&cal) {
                if found.len() >= MAX_CALENDAR_COLLECTIONS {
                    break;
                }
                found.push(cal);
            }
        }
        if found.len() >= MAX_CALENDAR_COLLECTIONS {
            break;
        }

        let homes = extract_property_hrefs(&xml, "calendar-home-set", &final_url);
        let (targets, next_depth) = if homes.is_empty() {
            (
                extract_property_hrefs(&xml, "current-user-principal", &final_url),
                "0",
            )
        } else {
            (homes, "1")
        };

        for target in targets {
            if visited.contains(&target) || queue.iter().any(|(u, _)| u == &target) {
                continue;
            }
            if queue.len() >= MAX_DISCOVERY_STEPS {
                break;
            }
            queue.push_back((target, next_depth.to_owned()));
        }
    }

    if found.is_empty() {
        if let Some(err) = first_error {
            Err(err)
        } else {
            Ok(None)
        }
    } else {
        Ok(Some(found))
    }
}

fn fetch_collection(
    client: &mut DavClient<'_>,
    collection_href: &str,
    opts: &IcsParseOptions,
) -> Result<Vec<CalendarEvent>, DavError> {
    let report_xml = build_caldav_report_xml(opts.window_start_unix_secs, opts.window_end_unix_secs);
    let (mut xml, mut collection_url) =
        client.read_multistatus("REPORT", collection_href, "1", &report_xml)?;

    let mut chunks = parse_caldav_multistatus_xml(&xml).map_err(DavError::text)?;
    if chunks.is_empty() && (multistatus_error_code(&xml).is_some() || !parse_response_items(&xml).is_empty())
    {
        if let Some(code @ (401 | 403)) = multistatus_error_code(&xml) {
            return Err(DavError::status(client.account.provider, code, &collection_url));
        }

        let mut hrefs = collect_event_resource_hrefs(&xml, &collection_url)?;
        if hrefs.is_empty() {
            let (listing_xml, listing_url) = client.read_multistatus(
                "PROPFIND",
                &collection_url.as_url_string(),
                "1",
                PROPFIND_DISCOVERY_BODY,
            )?;
            if let Some(code @ (401 | 403)) = multistatus_error_code(&listing_xml) {
                return Err(DavError::status(client.account.provider, code, &listing_url));
            }
            hrefs = collect_event_resource_hrefs(&listing_xml, &listing_url)?;
            collection_url = listing_url;
            if hrefs.is_empty() {
                if let Some(code) = multistatus_error_code(&xml) {
                    return Err(DavError::status(client.account.provider, code, &collection_url));
                }
                return Ok(Vec::new());
            }
        }

        let multiget_body = build_caldav_multiget_xml(&hrefs);
        let (mg_xml, _) = client.read_multistatus(
            "REPORT",
            &collection_url.as_url_string(),
            "1",
            &multiget_body,
        )?;
        xml = mg_xml;
        chunks = parse_caldav_multistatus_xml(&xml).map_err(DavError::text)?;
        if chunks.is_empty() && let Some(code) = multistatus_error_code(&xml) {
            return Err(DavError::status(client.account.provider, code, &collection_url));
        }
    }

    let mut events = Vec::new();
    for ics in chunks {
        events.extend(parse_ics_events(&ics, opts));
    }
    Ok(merge_and_dedup_events(events))
}

/// Builds a `REPORT calendar-multiget` XML request for the given resource hrefs.
pub fn build_caldav_multiget_xml(hrefs: &[String]) -> String {
    let mut href_nodes = String::new();
    for href in hrefs {
        let escaped = href
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        href_nodes.push_str(&format!("  <d:href>{escaped}</d:href>\n"));
    }
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<c:calendar-multiget xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:prop>
    <d:getetag/>
    <c:calendar-data/>
  </d:prop>
{href_nodes}</c:calendar-multiget>"#
    )
}

struct DavResponseItem {
    href: String,
    is_calendar: bool,
    supports_vevent: bool,
}

fn parse_response_items(xml: &str) -> Vec<DavResponseItem> {
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for resp in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case("response"))
    {
        let Some(href) = resp
            .children()
            .find(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case("href"))
            .and_then(|n| n.text())
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
        else {
            continue;
        };

        let mut is_calendar = false;
        let mut saw_comp_set = false;
        let mut has_vevent = false;

        for node in resp.descendants().filter(|n| n.is_element()) {
            let local = node.tag_name().name();
            if local.eq_ignore_ascii_case("resourcetype")
                && node
                    .children()
                    .any(|c| c.is_element() && c.tag_name().name().eq_ignore_ascii_case("calendar"))
            {
                is_calendar = true;
            } else if local.eq_ignore_ascii_case("supported-calendar-component-set") {
                saw_comp_set = true;
                for comp in node.children().filter(|c| c.is_element()) {
                    if comp
                        .attribute("name")
                        .is_some_and(|v| v.eq_ignore_ascii_case("VEVENT"))
                    {
                        has_vevent = true;
                    }
                }
            }
        }

        items.push(DavResponseItem {
            href,
            is_calendar,
            supports_vevent: !saw_comp_set || has_vevent,
        });
    }
    items
}

fn extract_vevent_calendars(xml: &str, base: &ParsedUrl) -> Vec<String> {
    let items = parse_response_items(xml);
    let mut out = Vec::new();
    let any_calendar_tag = items.iter().any(|i| i.is_calendar);

    for item in &items {
        if !item.is_calendar || !item.supports_vevent {
            continue;
        }
        if let Ok(resolved) = base.join(&item.href) {
            let url = resolved.as_url_string();
            if !out.contains(&url) {
                out.push(url);
            }
            if out.len() >= MAX_CALENDAR_COLLECTIONS {
                break;
            }
        }
    }

    if out.is_empty() && !any_calendar_tag {
        let base_path = base.path.trim_end_matches('/');
        for item in &items {
            let Ok(resolved) = base.join(&item.href) else {
                continue;
            };
            let p = resolved.path.trim_end_matches('/');
            if p.is_empty()
                || p == base_path
                || p.contains("principals")
                || p.contains("calendar-home")
            {
                continue;
            }
            let last_seg = p.rsplit('/').next().unwrap_or("");
            if looks_like_uuid(last_seg) {
                out.push(resolved.as_url_string());
                break;
            }
        }
    }

    out
}

fn extract_property_hrefs(xml: &str, prop_name: &str, base: &ParsedUrl) -> Vec<String> {
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return Vec::new();
    };
    let mut urls = Vec::new();
    for node in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case(prop_name))
    {
        for href_node in node
            .descendants()
            .filter(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case("href"))
        {
            let Some(raw) = href_node.text().map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };
            if let Ok(resolved) = base.join(raw) {
                let full = resolved.as_url_string();
                if !urls.contains(&full) {
                    urls.push(full);
                }
                if urls.len() > MAX_DISCOVERY_STEPS {
                    return urls;
                }
            }
        }
    }
    urls
}

fn collect_event_resource_hrefs(xml: &str, collection_url: &ParsedUrl) -> Result<Vec<String>, DavError> {
    let mut hrefs = Vec::new();
    let base_trimmed = collection_url.path.trim_end_matches('/');
    for item in parse_response_items(xml) {
        let target = collection_url.join(&item.href).map_err(DavError::text)?;
        if target.origin() != collection_url.origin() {
            return Err(DavError::text("日历返回了跨源的日程资源地址，已拒绝读取"));
        }
        if item.is_calendar || target.path.trim_end_matches('/') == base_trimmed {
            continue;
        }
        let pq = target.path_and_query();
        if !hrefs.contains(&pq) {
            hrefs.push(pq);
        }
    }
    Ok(hrefs)
}

fn multistatus_error_code(xml: &str) -> Option<u16> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    for node in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case("status"))
    {
        let text = node.text().unwrap_or("").trim();
        let mut parts = text.split_whitespace();
        let _proto = parts.next();
        if let Some(code) = parts.next().and_then(|s| s.parse::<u16>().ok())
            && code >= 400
        {
            return Some(code);
        }
    }
    None
}

fn looks_like_uuid(segment: &str) -> bool {
    let bytes = segment.as_bytes();
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => *b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

fn format_transport_error(err: &ureq::Error) -> String {
    match err {
        ureq::Error::Timeout(_) => "连接远端日历超时（15 秒）".to_owned(),
        ureq::Error::HostNotFound => "无法解析远端日历域名，请检查网络或地址".to_owned(),
        ureq::Error::ConnectionFailed => "无法连接到远端日历服务器".to_owned(),
        ureq::Error::Tls(msg) => format!("TLS 安全校验失败：{msg}"),
        other => format!("网络请求异常：{other}"),
    }
}
