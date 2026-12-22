//! Read-only multi-source remote calendar sync client supporting:
//! - Feishu / DingTalk / WeCom / iCloud / Generic CalDAV (`REPORT calendar-query` XML)
//! - ICS subscription URLs (`https://` / `webcal://` HTTP GET)
//! - Exchange ActiveSync compatible read-only XML/ICS adapter
//!
//! Strictly read-only: never issues `PUT`, `DELETE`, `PROPPATCH`, or `MKCALENDAR`.

use std::io::Read;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STD;
use serde::{Deserialize, Serialize};
use shell_island_core::{CalendarEvent, CalendarProviderKind};
use time::OffsetDateTime;

use crate::ics::{
    IcsParseOptions, build_dedup_key, default_accent_rgb, extract_meeting_url,
    merge_and_dedup_events, parse_ics_datetime, parse_ics_events,
};

const MAX_REMOTE_CALENDAR_BYTES: usize = 4 * 1024 * 1024;
const HTTP_TIMEOUT_SECS: u64 = 12;

/// Authentication scheme for a remote read-only calendar subscription.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CalendarAuthKind {
    #[default]
    None,
    Basic {
        username: String,
        password: String,
    },
    Bearer {
        token: String,
    },
}

/// Configuration of one remote calendar source (strictly read-only).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarAccountConfig {
    pub id: String,
    pub provider: CalendarProviderKind,
    pub label: String,
    pub endpoint_url: String,
    #[serde(default)]
    pub auth: CalendarAuthKind,
    #[serde(default)]
    pub accent_rgb: [u8; 3],
    #[serde(default = "default_enabled")]
    pub enabled: bool,
}

const fn default_enabled() -> bool {
    true
}

impl CalendarAccountConfig {
    /// Returns the configured accent color or falls back to the provider's canonical color.
    pub const fn effective_accent_rgb(&self) -> [u8; 3] {
        if self.accent_rgb[0] == 0 && self.accent_rgb[1] == 0 && self.accent_rgb[2] == 0 {
            default_accent_rgb(self.provider)
        } else {
            self.accent_rgb
        }
    }
}

/// User-facing credential & setup guidance metadata for each remote calendar provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CalendarProviderGuide {
    pub provider: CalendarProviderKind,
    pub display_name: &'static str,
    pub default_endpoint_hint: &'static str,
    pub credential_hint: &'static str,
    pub protocol_note: &'static str,
    pub readonly_guarantee: &'static str,
}

/// Returns explicit credential guidance and read-only protocol notes for `provider`.
pub const fn provider_guide(provider: CalendarProviderKind) -> CalendarProviderGuide {
    const READONLY_NOTE: &str = "仅只读拉取（REPORT/GET），绝不反向修改或删除远端日程";
    match provider {
        CalendarProviderKind::Feishu => CalendarProviderGuide {
            provider,
            display_name: "飞书日历",
            default_endpoint_hint: "https://caldav.feishu.cn/ 或飞书日历 ICS 订阅链接",
            credential_hint: "在飞书日历「设置 → 第三方日历客户端」生成 CalDAV 专用账号与密码，或复制只读 ICS 链接",
            protocol_note: "支持 CalDAV REPORT 与 webcal/ICS 只读订阅",
            readonly_guarantee: READONLY_NOTE,
        },
        CalendarProviderKind::DingTalk => CalendarProviderGuide {
            provider,
            display_name: "钉钉日历",
            default_endpoint_hint: "https://calendar.dingtalk.com/dav/ 或钉钉日程订阅链接",
            credential_hint: "在钉钉「日程设置 → CalDAV/外部订阅」开启并获取专用密码或 ICS 订阅 URL",
            protocol_note: "支持 CalDAV REPORT 与 ICS 订阅拉取",
            readonly_guarantee: READONLY_NOTE,
        },
        CalendarProviderKind::WeCom => CalendarProviderGuide {
            provider,
            display_name: "企业微信日历",
            default_endpoint_hint: "https://caldav.wecom.work/ 或企微日历 CalDAV 集合地址",
            credential_hint: "在企业微信「日程 → 同步到第三方客户端」获取 CalDAV 服务器地址与专属密码",
            protocol_note: "支持标准 CalDAV REPORT calendar-query 只读查询",
            readonly_guarantee: READONLY_NOTE,
        },
        CalendarProviderKind::ICloud => CalendarProviderGuide {
            provider,
            display_name: "iCloud 日历",
            default_endpoint_hint: "https://caldav.icloud.com/<dsid>/calendars/<id>/",
            credential_hint: "使用 Apple ID 邮箱与在 appleid.apple.com 生成的「App 专用密码」",
            protocol_note: "支持 Apple CalDAV REPORT 只读查询及公共 webcal 订阅",
            readonly_guarantee: READONLY_NOTE,
        },
        CalendarProviderKind::CalDav => CalendarProviderGuide {
            provider,
            display_name: "自定义 CalDAV",
            default_endpoint_hint: "https://dav.example.com/calendars/user/default/",
            credential_hint: "填写标准 RFC 4791 CalDAV 日历集合 URL 与 Basic / Bearer 凭据",
            protocol_note: "使用 Depth: 1 的 REPORT calendar-query 拉取时间窗内 VEVENT",
            readonly_guarantee: READONLY_NOTE,
        },
        CalendarProviderKind::ExchangeActiveSync => CalendarProviderGuide {
            provider,
            display_name: "Exchange ActiveSync",
            default_endpoint_hint: "https://outlook.office365.com/Microsoft-Server-ActiveSync",
            credential_hint: "填写企业邮箱 EAS/OAuth 网关地址与只读 Bearer Token 或应用密码",
            protocol_note: "支持 EAS XML 日历响应解析与 ICS 桥接回退（严格只读）",
            readonly_guarantee: READONLY_NOTE,
        },
        CalendarProviderKind::IcsImport => CalendarProviderGuide {
            provider,
            display_name: "ICS 订阅链接",
            default_endpoint_hint: "https://example.com/calendar.ics 或 webcal://...",
            credential_hint: "粘贴公开或带令牌的 `.ics` 订阅地址（自动将 webcal:// 转为 https://）",
            protocol_note: "通过 HTTP GET 直接拉取 RFC 5545 日历流",
            readonly_guarantee: READONLY_NOTE,
        },
        CalendarProviderKind::Local => CalendarProviderGuide {
            provider,
            display_name: "本地日程",
            default_endpoint_hint: "仅存储于本机",
            credential_hint: "无需网络凭据",
            protocol_note: "本地 JSON 持久化",
            readonly_guarantee: "纯本地管理，不访问远端服务器",
        },
        CalendarProviderKind::MailInvite => CalendarProviderGuide {
            provider,
            display_name: "邮件日程邀请",
            default_endpoint_hint: "由邮件模块自动注入 `.ics` 附件",
            credential_hint: "复用邮件模块凭据",
            protocol_note: "自动与远端日历按标准化 dedup_key 合并去重",
            readonly_guarantee: "仅解析收到的邮件邀请附件",
        },
    }
}

/// Lists provider setup guides for all remotely syncable calendar providers.
pub fn all_provider_guides() -> Vec<CalendarProviderGuide> {
    [
        CalendarProviderKind::Feishu,
        CalendarProviderKind::DingTalk,
        CalendarProviderKind::WeCom,
        CalendarProviderKind::ICloud,
        CalendarProviderKind::CalDav,
        CalendarProviderKind::ExchangeActiveSync,
        CalendarProviderKind::IcsImport,
    ]
    .into_iter()
    .map(provider_guide)
    .collect()
}

/// Outcome of syncing a single remote calendar account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarSyncOutcome {
    pub account_id: String,
    pub events: Vec<CalendarEvent>,
    pub status_message: String,
    pub ok: bool,
}

/// Encodes the HTTP `Authorization` header value for [`CalendarAuthKind`].
pub fn build_auth_header(auth: &CalendarAuthKind) -> Option<String> {
    match auth {
        CalendarAuthKind::None => None,
        CalendarAuthKind::Basic { username, password } => {
            if username.trim().is_empty() && password.is_empty() {
                return None;
            }
            let encoded = BASE64_STD.encode(format!("{username}:{password}"));
            Some(format!("Basic {encoded}"))
        }
        CalendarAuthKind::Bearer { token } => {
            let trimmed = token.trim();
            (!trimmed.is_empty()).then(|| format!("Bearer {trimmed}"))
        }
    }
}

/// Normalizes a calendar endpoint URL (`webcal://` -> `https://`) and validates scheme.
pub fn normalize_calendar_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("日历地址不能为空".to_owned());
    }
    let normalized = if let Some(rest) = trimmed.strip_prefix("webcal://") {
        format!("https://{rest}")
    } else if let Some(rest) = trimmed.strip_prefix("webcals://") {
        format!("https://{rest}")
    } else {
        trimmed.to_owned()
    };
    if !(normalized.starts_with("https://") || normalized.starts_with("http://")) {
        return Err("日历地址须以 https://、http:// 或 webcal:// 开头".to_owned());
    }
    Ok(normalized)
}

/// Formats an RFC 4791 CalDAV `REPORT calendar-query` XML body for `[start_unix_secs, end_unix_secs]`.
pub fn build_caldav_report_xml(start_unix_secs: i64, end_unix_secs: i64) -> String {
    let start_str = format_utc_basic_stamp(start_unix_secs);
    let end_str = format_utc_basic_stamp(end_unix_secs);
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<C:calendar-query xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav">
  <D:prop>
    <D:getetag/>
    <C:calendar-data/>
  </D:prop>
  <C:filter>
    <C:comp-filter name="VCALENDAR">
      <C:comp-filter name="VEVENT">
        <C:time-range start="{start_str}" end="{end_str}"/>
      </C:comp-filter>
    </C:comp-filter>
  </C:filter>
</C:calendar-query>"#
    )
}

/// Extracts all `<calendar-data>` iCalendar payloads from a CalDAV `multistatus` XML response.
pub fn parse_caldav_multistatus_xml(xml: &str) -> Result<Vec<String>, String> {
    let doc = roxmltree::Document::parse(xml)
        .map_err(|e| format!("解析 CalDAV XML 响应失败: {e}"))?;
    let mut payloads = Vec::new();
    for node in doc.descendants() {
        if node.is_element() && node.tag_name().name().eq_ignore_ascii_case("calendar-data") {
            let text: String = node
                .children()
                .filter_map(|child| child.text())
                .collect();
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                payloads.push(trimmed.to_owned());
            }
        }
    }
    Ok(payloads)
}

/// Parses an Exchange ActiveSync XML calendar response (`<ApplicationData>` blocks) into events.
pub fn parse_eas_calendar_xml(
    xml: &str,
    source_label: &str,
    accent_rgb: [u8; 3],
    default_tz_offset_secs: i32,
) -> Result<Vec<CalendarEvent>, String> {
    let doc = roxmltree::Document::parse(xml)
        .map_err(|e| format!("解析 Exchange ActiveSync XML 失败: {e}"))?;
    let mut events = Vec::new();
    for app_data in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case("ApplicationData"))
    {
        let subject = child_text_ci(app_data, "Subject").unwrap_or_default();
        let location = child_text_ci(app_data, "Location").unwrap_or_default();
        let uid = child_text_ci(app_data, "UID").unwrap_or_default();
        let body = descendant_text_ci(app_data, "Data")
            .or_else(|| child_text_ci(app_data, "Body"))
            .unwrap_or_default();
        let all_day_flag = child_text_ci(app_data, "AllDayEvent")
            .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        let Some(start_raw) = child_text_ci(app_data, "StartTime") else {
            continue;
        };
        let Some((start_secs, parsed_all_day)) =
            parse_ics_datetime(&start_raw, "", default_tz_offset_secs)
        else {
            continue;
        };
        let all_day = all_day_flag || parsed_all_day;
        let end_secs = child_text_ci(app_data, "EndTime")
            .and_then(|v| parse_ics_datetime(&v, "", default_tz_offset_secs))
            .map(|(ts, _)| ts)
            .filter(|&ts| ts > start_secs)
            .unwrap_or_else(|| start_secs + if all_day { 86_400 } else { 3600 });

        let title = if subject.trim().is_empty() {
            "未命名会议".to_owned()
        } else {
            subject.trim().to_owned()
        };
        let uid_opt = (!uid.trim().is_empty()).then_some(uid.as_str());
        let dedup_key = build_dedup_key(uid_opt, &title, start_secs);
        let id = uid_opt.unwrap_or(&dedup_key).to_owned();
        let meeting_url = extract_meeting_url(&location).or_else(|| extract_meeting_url(&body));

        events.push(CalendarEvent {
            id,
            dedup_key,
            source: CalendarProviderKind::ExchangeActiveSync,
            source_label: source_label.to_owned(),
            title,
            location,
            start_unix_secs: start_secs,
            end_unix_secs: end_secs,
            all_day,
            accent_rgb,
            meeting_url,
            ignored: false,
        });
    }
    Ok(merge_and_dedup_events(events))
}

/// Read-only HTTP/CalDAV/ICS/EAS sync client backed by `ureq`.
#[derive(Clone)]
pub struct CalendarSyncClient {
    agent: ureq::Agent,
}

impl Default for CalendarSyncClient {
    fn default() -> Self {
        Self::new()
    }
}

impl CalendarSyncClient {
    /// Creates a hardened read-only sync client using platform TLS verification.
    pub fn new() -> Self {
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::NativeTls)
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .build();
        let cfg = ureq::config::Config::builder()
            .tls_config(tls)
            .timeout_global(Some(Duration::from_secs(HTTP_TIMEOUT_SECS)))
            .build();
        Self { agent: cfg.into() }
    }

    /// Synchronizes a single configured calendar account (strictly read-only).
    pub fn sync_account(
        &self,
        account: &CalendarAccountConfig,
        window_start: i64,
        window_end: i64,
        tz_offset_secs: i32,
    ) -> CalendarSyncOutcome {
        let guide = provider_guide(account.provider);
        let url = match normalize_calendar_url(&account.endpoint_url) {
            Ok(u) => u,
            Err(msg) => {
                return CalendarSyncOutcome {
                    account_id: account.id.clone(),
                    events: Vec::new(),
                    status_message: format!("{} 配置无效：{msg}（{}）", guide.display_name, guide.credential_hint),
                    ok: false,
                };
            }
        };

        let opts = IcsParseOptions {
            source: account.provider,
            source_label: if account.label.trim().is_empty() {
                guide.display_name.to_owned()
            } else {
                account.label.clone()
            },
            accent_rgb: account.effective_accent_rgb(),
            default_tz_offset_secs: tz_offset_secs,
            window_start_unix_secs: window_start,
            window_end_unix_secs: window_end,
        };

        let result = if is_direct_ics_subscription(account.provider, &url) {
            self.fetch_ics_subscription(&url, account, &opts)
        } else if account.provider == CalendarProviderKind::ExchangeActiveSync {
            self.fetch_eas_readonly(&url, account, &opts)
        } else {
            self.fetch_caldav_report(&url, account, &opts)
        };

        match result {
            Ok(events) => CalendarSyncOutcome {
                account_id: account.id.clone(),
                status_message: format!("{} 已只读同步 {} 条日程", opts.source_label, events.len()),
                events,
                ok: true,
            },
            Err(err) => CalendarSyncOutcome {
                account_id: account.id.clone(),
                events: Vec::new(),
                status_message: format!("{} 同步失败：{err}", opts.source_label),
                ok: false,
            },
        }
    }

    /// Synchronizes all enabled accounts and returns deduplicated merged events plus summary status.
    pub fn sync_all(
        &self,
        accounts: &[CalendarAccountConfig],
        window_start: i64,
        window_end: i64,
        tz_offset_secs: i32,
    ) -> (Vec<CalendarEvent>, String) {
        let active: Vec<&CalendarAccountConfig> =
            accounts.iter().filter(|a| a.enabled).collect();
        if active.is_empty() {
            return (Vec::new(), "仅本地日程（未启用远端日历）".to_owned());
        }

        let mut all_events = Vec::new();
        let mut ok_count = 0usize;
        let mut errs = Vec::new();
        for acc in &active {
            let outcome = self.sync_account(acc, window_start, window_end, tz_offset_secs);
            if outcome.ok {
                ok_count += 1;
                all_events.extend(outcome.events);
            } else {
                errs.push(outcome.status_message);
            }
        }
        let merged = merge_and_dedup_events(all_events);
        let status = if errs.is_empty() {
            format!("已只读同步 {ok_count} 个日历源（共 {} 条日程）", merged.len())
        } else if ok_count > 0 {
            format!(
                "部分同步成功（{ok_count}/{}），异常：{}",
                active.len(),
                errs.join("；")
            )
        } else {
            errs.join("；")
        };
        (merged, status)
    }

    fn fetch_ics_subscription(
        &self,
        url: &str,
        account: &CalendarAccountConfig,
        opts: &IcsParseOptions,
    ) -> Result<Vec<CalendarEvent>, String> {
        let mut builder = ureq::http::Request::builder()
            .method("GET")
            .uri(url)
            .header("Accept", "text/calendar, text/plain;q=0.9")
            .header("User-Agent", "NanoIsland-Daily/2.0 (ReadOnly)");
        if let Some(auth) = build_auth_header(&account.auth) {
            builder = builder.header("Authorization", auth);
        }
        let req = builder
            .body(())
            .map_err(|e| format!("构造 ICS 请求失败: {e}"))?;
        let text = self.execute_text_request(req, account.provider)?;
        Ok(parse_ics_events(&text, opts))
    }

    fn fetch_caldav_report(
        &self,
        url: &str,
        account: &CalendarAccountConfig,
        opts: &IcsParseOptions,
    ) -> Result<Vec<CalendarEvent>, String> {
        let report_xml =
            build_caldav_report_xml(opts.window_start_unix_secs, opts.window_end_unix_secs);
        let mut builder = ureq::http::Request::builder()
            .method("REPORT")
            .uri(url)
            .header("Depth", "1")
            .header("Content-Type", "application/xml; charset=utf-8")
            .header("User-Agent", "NanoIsland-Daily/2.0 (ReadOnly)");
        if let Some(auth) = build_auth_header(&account.auth) {
            builder = builder.header("Authorization", auth);
        }
        let req = builder
            .body(report_xml)
            .map_err(|e| format!("构造 CalDAV REPORT 请求失败: {e}"))?;
        let body = self.execute_text_request(req, account.provider)?;
        let ics_chunks = parse_caldav_multistatus_xml(&body)?;
        let mut events = Vec::new();
        for chunk in ics_chunks {
            events.extend(parse_ics_events(&chunk, opts));
        }
        Ok(merge_and_dedup_events(events))
    }

    fn fetch_eas_readonly(
        &self,
        url: &str,
        account: &CalendarAccountConfig,
        opts: &IcsParseOptions,
    ) -> Result<Vec<CalendarEvent>, String> {
        let mut builder = ureq::http::Request::builder()
            .method("GET")
            .uri(url)
            .header("MS-ASProtocolVersion", "14.1")
            .header("Accept", "application/xml, text/xml, text/calendar;q=0.8")
            .header("User-Agent", "NanoIsland-Daily/2.0 (ReadOnly-EAS)");
        if let Some(auth) = build_auth_header(&account.auth) {
            builder = builder.header("Authorization", auth);
        }
        let req = builder
            .body(())
            .map_err(|e| format!("构造 EAS 只读请求失败: {e}"))?;
        let body = self.execute_text_request(req, account.provider)?;
        if body.contains("BEGIN:VCALENDAR") {
            return Ok(parse_ics_events(&body, opts));
        }
        parse_eas_calendar_xml(
            &body,
            &opts.source_label,
            opts.accent_rgb,
            opts.default_tz_offset_secs,
        )
    }

    fn execute_text_request<B: ureq::AsSendBody>(
        &self,
        req: ureq::http::Request<B>,
        provider: CalendarProviderKind,
    ) -> Result<String, String> {
        let resp = self
            .agent
            .run(req)
            .map_err(|e| format_ureq_error(provider, &e))?;
        let mut reader = resp
            .into_body()
            .into_reader()
            .take((MAX_REMOTE_CALENDAR_BYTES + 1) as u64);
        let mut buf = Vec::with_capacity(8192);
        reader
            .read_to_end(&mut buf)
            .map_err(|e| format!("读取远端响应失败: {e}"))?;
        if buf.len() > MAX_REMOTE_CALENDAR_BYTES {
            return Err("远端日历响应超过 4 MiB 安全上限".to_owned());
        }
        String::from_utf8(buf).map_err(|_| "远端日历内容不是有效的 UTF-8 文本".to_owned())
    }
}

fn is_direct_ics_subscription(provider: CalendarProviderKind, url: &str) -> bool {
    if provider == CalendarProviderKind::IcsImport {
        return true;
    }
    let lower = url.to_ascii_lowercase();
    let path_part = lower.split('?').next().unwrap_or(&lower);
    path_part.ends_with(".ics") || lower.contains("format=ics")
}

fn format_ureq_error(provider: CalendarProviderKind, err: &ureq::Error) -> String {
    let guide = provider_guide(provider);
    match err {
        ureq::Error::StatusCode(401 | 403) => {
            format!("鉴权失败（HTTP 401/403），请检查凭据：{}", guide.credential_hint)
        }
        ureq::Error::StatusCode(404) => {
            format!("未找到日历集合（HTTP 404），请确认地址格式：{}", guide.default_endpoint_hint)
        }
        ureq::Error::StatusCode(code) => format!("远端返回 HTTP {code}"),
        ureq::Error::Timeout(_) => "连接远端日历超时（12 秒）".to_owned(),
        ureq::Error::HostNotFound => "无法解析远端日历域名，请检查网络或地址".to_owned(),
        ureq::Error::ConnectionFailed => "无法连接到远端日历服务器".to_owned(),
        ureq::Error::Tls(msg) => format!("TLS 安全校验失败：{msg}"),
        other => format!("网络请求异常：{other}"),
    }
}

fn format_utc_basic_stamp(unix_secs: i64) -> String {
    let Ok(dt) = OffsetDateTime::from_unix_timestamp(unix_secs) else {
        return "20260101T000000Z".to_owned();
    };
    format!(
        "{:04}{:02}{:02}T{:02}{:02}{:02}Z",
        dt.year(),
        u8::from(dt.month()),
        dt.day(),
        dt.hour(),
        dt.minute(),
        dt.second()
    )
}

fn child_text_ci(parent: roxmltree::Node<'_, '_>, tag: &str) -> Option<String> {
    parent
        .children()
        .find(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case(tag))
        .and_then(|n| n.text())
        .map(|s| s.trim().to_owned())
}

fn descendant_text_ci(parent: roxmltree::Node<'_, '_>, tag: &str) -> Option<String> {
    parent
        .descendants()
        .find(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case(tag))
        .and_then(|n| n.text())
        .map(|s| s.trim().to_owned())
}
