//! Read-only Exchange ActiveSync 14.0 (WeCom / self-hosted Exchange) protocol client.
//!
//! Strictly read-only:
//! - Uses HTTP `POST` with `Content-Type: application/vnd.ms-sync.wbxml` and `MS-ASProtocolVersion: 14.0`.
//! - Supports read-only `Provision` policy handshake on HTTP 449 or status 142/143/144,
//!   honestly reporting partial compliance (`Status=2`) and immediately refusing `<RemoteWipe>`.
//! - Filters `FolderSync` strictly to calendar folders (`Type` 8, 13, or nested 1/18 under 8/13);
//!   mail, contact, and task folders are never touched.
//! - Paginates `Sync` responses and converts calendar items (including timezone offset, all-day,
//!   recurrence rules, exceptions, and meeting URLs) into standard [`CalendarEvent`] entries.

use std::collections::BTreeMap;
use std::io::Read;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STD;
use shell_island_core::{CalendarEvent, CalendarProviderKind};
use time::{OffsetDateTime, PrimitiveDateTime, UtcOffset};

use crate::caldav::{CalendarAccountConfig, CalendarAuthKind, build_auth_header, provider_guide};
use crate::ics::{IcsParseOptions, merge_and_dedup_events, parse_ics_events};
use crate::wbxml::invalid_wbxml_err;
pub use crate::wbxml::{
    PAGE_AIRSYNC, PAGE_AIRSYNC_BASE, PAGE_CALENDAR, PAGE_FOLDER_HIERARCHY, PAGE_PROVISION,
    WbxmlNode, decode_wbxml, encode_wbxml,
};

const NEEDS_PROVISION: [&str; 3] = ["142", "143", "144"];
const MAX_EAS_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
const MAX_SYNC_PAGES: usize = 100;

/// Normalizes a user-supplied Exchange/WeCom URL to the `/Microsoft-Server-ActiveSync` endpoint.
pub fn resolve_eas_endpoint(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Exchange 服务器地址不能为空".to_owned());
    }
    let with_scheme = if trimmed.contains("://") {
        trimmed.to_owned()
    } else {
        format!("https://{trimmed}")
    };
    let uri: ureq::http::Uri = with_scheme
        .parse()
        .map_err(|_| "Exchange 服务器地址格式无效".to_owned())?;
    let scheme = uri.scheme_str().unwrap_or("");
    let authority = uri
        .authority()
        .ok_or_else(|| "Exchange 服务器地址缺少主机名".to_owned())?;
    if authority.as_str().contains('@') {
        return Err("日历服务器地址不安全：禁止在 URL 中内嵌账号密码".to_owned());
    }
    let host = authority.host();
    let is_local = is_loopback_host(host);
    if !(scheme.eq_ignore_ascii_case("https")
        || (scheme.eq_ignore_ascii_case("http") && is_local))
    {
        return Err("Exchange 日历地址必须使用 https://（仅本机回环测试允许 http://）".to_owned());
    }
    let path = uri.path();
    let clean_path = path.trim_end_matches('/');
    if clean_path
        .to_ascii_lowercase()
        .ends_with("/microsoft-server-activesync")
    {
        return Ok(format!(
            "{}://{}{}",
            scheme.to_ascii_lowercase(),
            authority.as_str(),
            path
        ));
    }
    Ok(format!(
        "{}://{}/Microsoft-Server-ActiveSync",
        scheme.to_ascii_lowercase(),
        authority.as_str()
    ))
}

fn is_loopback_host(host: &str) -> bool {
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    bare.eq_ignore_ascii_case("localhost")
        || bare
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

fn percent_encode_query(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn account_username(account: &CalendarAccountConfig) -> &str {
    match &account.auth {
        CalendarAuthKind::Basic { username, .. } => username.trim(),
        _ => "",
    }
}

struct EasSession<'a> {
    agent: &'a ureq::Agent,
    endpoint: String,
    account: &'a CalendarAccountConfig,
    label: String,
    policy_key: Option<String>,
    provisioned: bool,
}

impl<'a> EasSession<'a> {
    fn new(
        agent: &'a ureq::Agent,
        endpoint: String,
        account: &'a CalendarAccountConfig,
        label: String,
    ) -> Self {
        Self {
            agent,
            endpoint,
            account,
            label,
            policy_key: None,
            provisioned: false,
        }
    }

    fn send(&mut self, cmd: &str, root: &WbxmlNode) -> Result<WbxmlNode, String> {
        match self.raw_command(cmd, root) {
            Err(EasHttpErr::NeedsProvision) if !self.provisioned => {
                self.provision()?;
                self.raw_command(cmd, root).map_err(EasHttpErr::into_message)
            }
            Ok(node) if !self.provisioned && NEEDS_PROVISION.contains(&top_status(&node)) => {
                self.provision()?;
                self.raw_command(cmd, root).map_err(EasHttpErr::into_message)
            }
            Ok(node) => Ok(node),
            Err(err) => Err(err.into_message()),
        }
    }

    fn provision(&mut self) -> Result<(), String> {
        self.provisioned = true;
        let refused = || {
            format!(
                "{}要求设备满足安全策略（如锁屏密码、远程擦除），NanoIsland 只读客户端不执行这些管控；请联系管理员允许不受管控的设备",
                self.label
            )
        };
        let first = self
            .raw_command_with_policy("Provision", &provision_request(None), None)
            .map_err(EasHttpErr::into_message)?;
        if first.child(PAGE_PROVISION, 0x0c).is_some() {
            return Err(refused());
        }
        let policy = first
            .child(PAGE_PROVISION, 6)
            .and_then(|n| n.child(PAGE_PROVISION, 7))
            .ok_or_else(invalid_wbxml_err)?;
        if first.text(PAGE_PROVISION, 0x0b) != "1" || policy.text(PAGE_PROVISION, 0x0b) != "1" {
            return Err(refused());
        }
        let temp_key = policy.required(PAGE_PROVISION, 9)?.to_owned();
        let second = self
            .raw_command_with_policy(
                "Provision",
                &provision_request(Some(&temp_key)),
                Some(&temp_key),
            )
            .map_err(EasHttpErr::into_message)?;
        if second.child(PAGE_PROVISION, 0x0c).is_some() {
            return Err(refused());
        }
        let policy = second
            .child(PAGE_PROVISION, 6)
            .and_then(|n| n.child(PAGE_PROVISION, 7))
            .ok_or_else(refused)?;
        if second.text(PAGE_PROVISION, 0x0b) != "1" || policy.text(PAGE_PROVISION, 0x0b) != "1" {
            return Err(refused());
        }
        let final_key = policy
            .required(PAGE_PROVISION, 9)
            .map_err(|_| refused())?
            .to_owned();
        self.policy_key = Some(final_key);
        Ok(())
    }

    fn raw_command(&self, cmd: &str, root: &WbxmlNode) -> Result<WbxmlNode, EasHttpErr> {
        self.raw_command_with_policy(cmd, root, self.policy_key.as_deref())
    }

    fn raw_command_with_policy(
        &self,
        cmd: &str,
        root: &WbxmlNode,
        policy: Option<&str>,
    ) -> Result<WbxmlNode, EasHttpErr> {
        let user = percent_encode_query(account_username(self.account));
        let url = format!(
            "{}?Cmd={cmd}&User={user}&DeviceId=NanoIslandCal01&DeviceType=NanoDock",
            self.endpoint
        );
        let mut builder = ureq::http::Request::builder()
            .method("POST")
            .uri(&url)
            .header("MS-ASProtocolVersion", "14.0")
            .header("Content-Type", "application/vnd.ms-sync.wbxml")
            .header("User-Agent", "NanoIsland-Daily/3.0 (ReadOnly-EAS)");
        if let Some(auth) = build_auth_header(&self.account.auth) {
            builder = builder.header("Authorization", auth);
        }
        if let Some(key) = policy {
            builder = builder.header("X-MS-PolicyKey", key);
        }
        let body = encode_wbxml(root);
        let req = builder
            .body(body)
            .map_err(|e| EasHttpErr::Message(format!("构造 Exchange ActiveSync 请求失败: {e}")))?;

        let resp = self
            .agent
            .run(req)
            .map_err(|e| EasHttpErr::Message(format_eas_transport_error(self.account.provider, &e)))?;
        let status = resp.status().as_u16();
        if status == 449 {
            return Err(EasHttpErr::NeedsProvision);
        }
        if status != 200 {
            return Err(EasHttpErr::Message(format_eas_status(
                self.account.provider,
                status,
            )));
        }

        let mut bytes = Vec::new();
        resp.into_body()
            .into_reader()
            .take((MAX_EAS_RESPONSE_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|e| EasHttpErr::Message(format!("读取 Exchange 响应失败: {e}")))?;
        if bytes.len() > MAX_EAS_RESPONSE_BYTES {
            return Err(EasHttpErr::Message(format!(
                "{}单次返回的日程数据超过上限，无法完整同步",
                self.label
            )));
        }
        decode_wbxml(&bytes).map_err(EasHttpErr::Message)
    }
}

enum EasHttpErr {
    NeedsProvision,
    Message(String),
}

impl EasHttpErr {
    fn into_message(self) -> String {
        match self {
            Self::NeedsProvision => "服务器要求设备策略握手（HTTP 449）".to_owned(),
            Self::Message(m) => m,
        }
    }
}

fn provision_request(acknowledge: Option<&str>) -> WbxmlNode {
    let mut policy = vec![WbxmlNode::new(
        PAGE_PROVISION,
        8,
        "MS-EAS-Provisioning-WBXML",
        Vec::new(),
    )];
    if let Some(key) = acknowledge {
        policy.push(WbxmlNode::new(PAGE_PROVISION, 9, key, Vec::new()));
        policy.push(WbxmlNode::new(PAGE_PROVISION, 0x0b, "2", Vec::new()));
    }
    WbxmlNode::new(
        PAGE_PROVISION,
        5,
        "",
        vec![WbxmlNode::new(
            PAGE_PROVISION,
            6,
            "",
            vec![WbxmlNode::new(PAGE_PROVISION, 7, "", policy)],
        )],
    )
}

fn top_status(node: &WbxmlNode) -> &str {
    match node.page {
        PAGE_FOLDER_HIERARCHY => node.text(PAGE_FOLDER_HIERARCHY, 0x0c),
        PAGE_AIRSYNC => node.text(PAGE_AIRSYNC, 0x0e),
        _ => "",
    }
}

fn check_status(node: &WbxmlNode, page: u8, tag: u8, label: &str) -> Result<(), String> {
    match node.required(page, tag)? {
        "1" => Ok(()),
        code if NEEDS_PROVISION.contains(&code) => Err(format!(
            "{label}要求设备满足安全策略，NanoIsland 只读客户端不执行这些管控；请联系管理员允许不受管控的设备"
        )),
        code => Err(format!("{label}同步失败（Exchange 状态 {code}），请检查日历授权后重试")),
    }
}

fn sync_request(collection_id: &str, sync_key: &str) -> WbxmlNode {
    let mut fields = vec![
        WbxmlNode::new(PAGE_AIRSYNC, 0x0b, sync_key, Vec::new()),
        WbxmlNode::new(PAGE_AIRSYNC, 0x12, collection_id, Vec::new()),
    ];
    if sync_key != "0" {
        fields.extend([
            WbxmlNode::new(PAGE_AIRSYNC, 0x13, "1", Vec::new()),
            WbxmlNode::new(PAGE_AIRSYNC, 0x15, "100", Vec::new()),
            WbxmlNode::new(
                PAGE_AIRSYNC,
                0x17,
                "",
                vec![WbxmlNode::new(PAGE_AIRSYNC, 0x18, "0", Vec::new())],
            ),
        ]);
    }
    WbxmlNode::new(
        PAGE_AIRSYNC,
        5,
        "",
        vec![WbxmlNode::new(
            PAGE_AIRSYNC,
            0x1c,
            "",
            vec![WbxmlNode::new(PAGE_AIRSYNC, 0x0f, "", fields)],
        )],
    )
}

struct EasFolder {
    id: String,
    parent: String,
    kind: String,
}

fn is_calendar_folder(folder: &EasFolder, all: &[EasFolder]) -> bool {
    if matches!(folder.kind.as_str(), "8" | "13") {
        return true;
    }
    if !matches!(folder.kind.as_str(), "1" | "18") {
        return false;
    }
    let mut parent = folder.parent.as_str();
    for _ in 0..16 {
        let Some(up) = all.iter().find(|f| f.id == parent) else {
            return false;
        };
        if matches!(up.kind.as_str(), "8" | "13") {
            return true;
        }
        parent = up.parent.as_str();
    }
    false
}

fn sync_folder(
    session: &mut EasSession<'_>,
    folder_id: &str,
) -> Result<BTreeMap<String, WbxmlNode>, String> {
    let mut key = "0".to_owned();
    let mut items = BTreeMap::new();
    for page_idx in 0..=MAX_SYNC_PAGES {
        if page_idx == MAX_SYNC_PAGES {
            return Err(format!("{}日程分页数量超过上限，无法完整同步", session.label));
        }
        let resp = session.send("Sync", &sync_request(folder_id, &key))?;
        if resp.child(PAGE_AIRSYNC, 0x0e).is_some() {
            check_status(&resp, PAGE_AIRSYNC, 0x0e, &session.label)?;
        }
        let collection = resp
            .child(PAGE_AIRSYNC, 0x1c)
            .and_then(|n| n.child(PAGE_AIRSYNC, 0x0f))
            .ok_or_else(invalid_wbxml_err)?;
        check_status(collection, PAGE_AIRSYNC, 0x0e, &session.label)?;
        let next_key = collection.required(PAGE_AIRSYNC, 0x0b)?.to_owned();
        let has_more = collection.child(PAGE_AIRSYNC, 0x14).is_some();
        if next_key == "0" || (next_key == key && has_more) {
            return Err(invalid_wbxml_err());
        }
        if let Some(commands) = collection.child(PAGE_AIRSYNC, 0x16) {
            for change in &commands.children {
                if change.page != PAGE_AIRSYNC {
                    continue;
                }
                let server_id = change.required(PAGE_AIRSYNC, 0x0d)?;
                match change.tag {
                    7 | 8 => {
                        let app_data = change
                            .child(PAGE_AIRSYNC, 0x1d)
                            .ok_or_else(invalid_wbxml_err)?;
                        items.insert(server_id.to_owned(), app_data.clone());
                    }
                    9 | 0x21 => {
                        items.remove(server_id);
                    }
                    _ => return Err(invalid_wbxml_err()),
                }
            }
        }
        let is_initial = key == "0";
        key = next_key;
        if !is_initial && !has_more {
            break;
        }
    }
    Ok(items)
}

/// Fetches calendar events from an Exchange ActiveSync 14.0 / WeCom server using MS-ASWBXML `POST`.
pub fn fetch_eas_calendar(
    agent: &ureq::Agent,
    account: &CalendarAccountConfig,
    opts: &IcsParseOptions,
) -> Result<Vec<CalendarEvent>, String> {
    let endpoint = resolve_eas_endpoint(&account.endpoint_url)?;
    let mut session = EasSession::new(agent, endpoint, account, opts.source_label.clone());

    let folder_req = WbxmlNode::new(
        PAGE_FOLDER_HIERARCHY,
        0x16,
        "",
        vec![WbxmlNode::new(PAGE_FOLDER_HIERARCHY, 0x12, "0", Vec::new())],
    );
    let folders_resp = session.send("FolderSync", &folder_req)?;
    check_status(
        &folders_resp,
        PAGE_FOLDER_HIERARCHY,
        0x0c,
        &opts.source_label,
    )?;
    let changes = folders_resp
        .child(PAGE_FOLDER_HIERARCHY, 0x0e)
        .ok_or_else(invalid_wbxml_err)?;

    let all_folders: Vec<EasFolder> = changes
        .children
        .iter()
        .filter(|n| n.page == PAGE_FOLDER_HIERARCHY && n.tag == 0x0f)
        .map(|n| EasFolder {
            id: n.text(PAGE_FOLDER_HIERARCHY, 8).to_owned(),
            parent: n.text(PAGE_FOLDER_HIERARCHY, 9).to_owned(),
            kind: n.text(PAGE_FOLDER_HIERARCHY, 0x0a).to_owned(),
        })
        .collect();

    let mut events = Vec::new();
    let mut calendar_count = 0usize;
    let mut synced_count = 0usize;
    let mut first_error: Option<String> = None;

    for folder in &all_folders {
        if folder.id.is_empty() || !is_calendar_folder(folder, &all_folders) {
            continue;
        }
        calendar_count += 1;
        let items = match sync_folder(&mut session, &folder.id) {
            Ok(items) => items,
            Err(err) => {
                first_error.get_or_insert(err);
                continue;
            }
        };
        synced_count += 1;

        let mut ics = String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n");
        for (server_id, item) in &items {
            let fallback_uid = format!("{}:{}:{server_id}", account.id, folder.id);
            if let Ok(vevent) = eas_item_to_vevent_ics(item, &fallback_uid) {
                ics.push_str(&vevent);
            }
        }
        ics.push_str("END:VCALENDAR\r\n");
        events.extend(parse_ics_events(&ics, opts));
    }

    if calendar_count == 0 {
        return Err(if account.provider == CalendarProviderKind::WeCom {
            "企业微信未返回可同步的日历，请确认已开启日程同步".to_owned()
        } else {
            format!("{}账号下没有可同步的日历文件夹", opts.source_label)
        });
    }
    if synced_count == 0 {
        return Err(first_error.unwrap_or_else(invalid_wbxml_err));
    }
    Ok(merge_and_dedup_events(events))
}

/// Converts an EAS Calendar `ApplicationData` WBXML node into one or more RFC 5545 `VEVENT` blocks.
pub fn eas_item_to_vevent_ics(item: &WbxmlNode, fallback_uid: &str) -> Result<String, String> {
    if matches!(item.text(PAGE_CALENDAR, 0x18), "5" | "7") {
        return Ok(String::new());
    }
    let uid = if item.text(PAGE_CALENDAR, 0x28).is_empty() {
        fallback_uid
    } else {
        item.text(PAGE_CALENDAR, 0x28)
    };
    let start_ts = parse_eas_utc_stamp(item.required(PAGE_CALENDAR, 0x27)?)?;
    let end_ts = parse_eas_utc_stamp(item.required(PAGE_CALENDAR, 0x12)?)?;
    let all_day = item.text(PAGE_CALENDAR, 6) == "1";

    let tz_b64 = item.text(PAGE_CALENDAR, 5);
    let offset_secs = decode_eas_timezone_offset(tz_b64)?;

    let recurring = item.child(PAGE_CALENDAR, 0x1b).is_some();
    let tzid_label = if recurring && offset_secs != 0 && !all_day && offset_secs % 3600 == 0 {
        let hours = offset_secs / 3600;
        (-12..=14)
            .contains(&hours)
            .then(|| format!("Etc/GMT{:+}", -hours))
    } else {
        None
    };

    let format_time_line = |name: &str, unix_secs: i64| -> String {
        if all_day {
            let local = unix_secs.saturating_add(offset_secs);
            format!("{name};VALUE=DATE:{}\r\n", format_yyyymmdd_utc(local))
        } else if let Some(zone) = &tzid_label {
            let local = unix_secs.saturating_add(offset_secs);
            format!("{name};TZID={zone}:{}\r\n", format_basic_local(local))
        } else {
            format!("{name}:{}Z\r\n", format_basic_local(unix_secs))
        }
    };

    let mut out = format!(
        "BEGIN:VEVENT\r\nUID:{}\r\nSUMMARY:{}\r\n{}{}",
        escape_ics_text(uid),
        escape_ics_text(item.text(PAGE_CALENDAR, 0x26)),
        format_time_line("DTSTART", start_ts),
        format_time_line("DTEND", end_ts),
    );

    for (prop, tag) in [
        ("LOCATION", 0x17),
        ("X-MICROSOFT-ONLINEMEETINGCONFLINK", 0x38),
        ("X-MICROSOFT-ONLINEMEETINGEXTERNALLINK", 0x39),
    ] {
        let val = item.text(PAGE_CALENDAR, tag);
        if !val.is_empty() {
            out.push_str(&format!("{prop}:{}\r\n", escape_ics_text(val)));
        }
    }

    if let Some(body_text) = extract_eas_body_text(item) {
        out.push_str(&format!("DESCRIPTION:{}\r\n", escape_ics_text(body_text)));
    }

    if let Some(rule_node) = item.child(PAGE_CALENDAR, 0x1b) {
        let rrule =
            build_eas_rrule(rule_node, (tz_b64.is_empty() && !all_day).then_some(start_ts))?;
        out.push_str(&rrule);
    }
    out.push_str("END:VEVENT\r\n");

    if let Some(exceptions) = item.child(PAGE_CALENDAR, 0x14) {
        let duration = end_ts.saturating_sub(start_ts);
        for exc in &exceptions.children {
            if exc.page != PAGE_CALENDAR || exc.tag != 0x13 {
                continue;
            }
            let Ok(orig_ts) = parse_eas_utc_stamp(exc.required(PAGE_CALENDAR, 0x16)?) else {
                continue;
            };
            let cancelled = exc.text(PAGE_CALENDAR, 0x15) == "1"
                || matches!(exc.text(PAGE_CALENDAR, 0x18), "5" | "7");
            if cancelled {
                out.push_str(&format!(
                    "BEGIN:VEVENT\r\nUID:{}\r\n{}STATUS:CANCELLED\r\n{}END:VEVENT\r\n",
                    escape_ics_text(uid),
                    format_time_line("DTSTART", orig_ts),
                    format_time_line("RECURRENCE-ID", orig_ts),
                ));
                continue;
            }
            let mut changed = item.clone();
            changed
                .children
                .retain(|n| !(n.page == PAGE_CALENDAR && matches!(n.tag, 0x1b | 0x14)));
            for (tag, val) in [
                (0x27, format!("{}Z", format_basic_local(orig_ts))),
                (
                    0x12,
                    format!("{}Z", format_basic_local(orig_ts.saturating_add(duration))),
                ),
            ] {
                changed
                    .children
                    .retain(|n| !(n.page == PAGE_CALENDAR && n.tag == tag));
                changed
                    .children
                    .push(WbxmlNode::new(PAGE_CALENDAR, tag, &val, Vec::new()));
            }
            for field in &exc.children {
                changed
                    .children
                    .retain(|n| !(n.page == field.page && n.tag == field.tag));
                changed.children.push(field.clone());
            }
            if let Ok(instance) = eas_item_to_vevent_ics(&changed, uid) {
                let with_rec_id = instance.replacen(
                    "END:VEVENT",
                    &format!("{}END:VEVENT", format_time_line("RECURRENCE-ID", orig_ts)),
                    1,
                );
                out.push_str(&with_rec_id);
            }
        }
    }

    Ok(out)
}

fn extract_eas_body_text(item: &WbxmlNode) -> Option<&str> {
    if let Some(body) = item.child(PAGE_AIRSYNC_BASE, 0x0a) {
        let data = body.text(PAGE_AIRSYNC_BASE, 0x0b);
        if !data.is_empty() {
            return Some(data);
        }
    }
    let legacy = item.text(PAGE_CALENDAR, 0x0b);
    (!legacy.is_empty()).then_some(legacy)
}

fn decode_eas_timezone_offset(tz_b64: &str) -> Result<i64, String> {
    if tz_b64.is_empty() {
        return Ok(0);
    }
    let bytes = BASE64_STD
        .decode(tz_b64)
        .map_err(|_| invalid_wbxml_err())?;
    if bytes.len() != 172 {
        return Err(invalid_wbxml_err());
    }
    let bias = i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as i64;
    let std_bias = i32::from_le_bytes([bytes[84], bytes[85], bytes[86], bytes[87]]) as i64;
    Ok(-(bias + std_bias) * 60)
}

fn build_eas_rrule(
    rule: &WbxmlNode,
    utc_start_without_tz: Option<i64>,
) -> Result<String, String> {
    let kind = rule.required(PAGE_CALENDAR, 0x1c)?;
    let freq = match kind {
        "0" => "DAILY",
        "1" => "WEEKLY",
        "2" | "3" => "MONTHLY",
        "5" | "6" => "YEARLY",
        _ => return Err("暂不支持返回的重复日程类型".to_owned()),
    };
    if !matches!(rule.text(PAGE_CALENDAR, 0x37), "" | "0" | "1") {
        return Err("暂不支持非公历重复日程".to_owned());
    }
    let mut out = format!("RRULE:FREQ={freq}");
    for (tag, name) in [
        (0x1f, "INTERVAL"),
        (0x1e, "COUNT"),
        (0x21, "BYMONTHDAY"),
        (0x23, "BYMONTH"),
    ] {
        let raw = rule.text(PAGE_CALENDAR, tag);
        if !raw.is_empty() {
            let val: u32 = raw.parse().map_err(|_| invalid_wbxml_err())?;
            if val == 0 {
                return Err(invalid_wbxml_err());
            }
            out.push_str(&format!(";{name}={val}"));
        }
    }
    let until_raw = rule.text(PAGE_CALENDAR, 0x1d);
    if !until_raw.is_empty() {
        let ts = parse_eas_utc_stamp(until_raw)?;
        out.push_str(&format!(";UNTIL={}Z", format_basic_local(ts)));
    }
    let dow_raw = rule.text(PAGE_CALENDAR, 0x20);
    if !dow_raw.is_empty() {
        let mut bits: u8 = dow_raw.parse().map_err(|_| invalid_wbxml_err())?;
        if let Some(start_ts) = utc_start_without_tz.filter(|_| kind == "1") {
            let mask_for = |ts: i64| -> u8 {
                let sun0 = OffsetDateTime::from_unix_timestamp(ts)
                    .map(|dt| dt.weekday().number_days_from_sunday())
                    .unwrap_or(0);
                1u8 << sun0
            };
            if [start_ts - 12 * 3600, start_ts + 14 * 3600]
                .into_iter()
                .any(|shifted| bits == mask_for(shifted))
            {
                bits = mask_for(start_ts);
            }
        }
        let days: Vec<&str> = ["SU", "MO", "TU", "WE", "TH", "FR", "SA"]
            .into_iter()
            .enumerate()
            .filter_map(|(i, code)| ((bits & (1u8 << i)) != 0).then_some(code))
            .collect();
        if days.is_empty() {
            return Err(invalid_wbxml_err());
        }
        out.push_str(&format!(";BYDAY={}", days.join(",")));
    }
    if matches!(kind, "3" | "6") {
        let week: i32 = rule
            .required(PAGE_CALENDAR, 0x22)?
            .parse()
            .map_err(|_| invalid_wbxml_err())?;
        if !(1..=5).contains(&week) {
            return Err(invalid_wbxml_err());
        }
        let pos = if week == 5 { -1 } else { week };
        out.push_str(&format!(";BYSETPOS={pos}"));
    }
    out.push_str("\r\n");
    Ok(out)
}

fn parse_eas_utc_stamp(value: &str) -> Result<i64, String> {
    let trimmed = value.trim();
    let clean = trimmed
        .strip_suffix('Z')
        .or_else(|| trimmed.strip_suffix('z'))
        .unwrap_or(trimmed);
    let compact: String = clean.chars().filter(|&c| c != '-' && c != ':').collect();
    let (date_part, time_part) = compact
        .split_once('T')
        .or_else(|| compact.split_once('t'))
        .ok_or_else(invalid_wbxml_err)?;
    if date_part.len() != 8 || time_part.len() < 6 {
        return Err(invalid_wbxml_err());
    }
    let year: i32 = date_part[0..4].parse().map_err(|_| invalid_wbxml_err())?;
    let month_num: u8 = date_part[4..6].parse().map_err(|_| invalid_wbxml_err())?;
    let day: u8 = date_part[6..8].parse().map_err(|_| invalid_wbxml_err())?;
    let hour: u8 = time_part[0..2].parse().map_err(|_| invalid_wbxml_err())?;
    let min: u8 = time_part[2..4].parse().map_err(|_| invalid_wbxml_err())?;
    let sec: u8 = time_part[4..6].parse().map_err(|_| invalid_wbxml_err())?;
    let month = time::Month::try_from(month_num).map_err(|_| invalid_wbxml_err())?;
    let date =
        time::Date::from_calendar_date(year, month, day).map_err(|_| invalid_wbxml_err())?;
    let tod = time::Time::from_hms(hour, min, sec).map_err(|_| invalid_wbxml_err())?;
    Ok(PrimitiveDateTime::new(date, tod)
        .assume_offset(UtcOffset::UTC)
        .unix_timestamp())
}

fn format_yyyymmdd_utc(unix_secs: i64) -> String {
    let Ok(dt) = OffsetDateTime::from_unix_timestamp(unix_secs) else {
        return "20260101".to_owned();
    };
    format!("{:04}{:02}{:02}", dt.year(), u8::from(dt.month()), dt.day())
}

fn format_basic_local(unix_secs: i64) -> String {
    let Ok(dt) = OffsetDateTime::from_unix_timestamp(unix_secs) else {
        return "20260101T000000".to_owned();
    };
    format!(
        "{:04}{:02}{:02}T{:02}{:02}{:02}",
        dt.year(),
        u8::from(dt.month()),
        dt.day(),
        dt.hour(),
        dt.minute(),
        dt.second()
    )
}

fn escape_ics_text(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('\r', "")
        .replace('\n', "\\n")
        .replace(';', "\\;")
        .replace(',', "\\,")
}

fn format_eas_status(provider: CalendarProviderKind, code: u16) -> String {
    let guide = provider_guide(provider);
    match code {
        401 => format!("验证账号失败（HTTP 401），请核对凭据：{}", guide.credential_hint),
        403 => "Exchange 服务器拒绝访问（HTTP 403），请检查账号权限与设备策略".to_owned(),
        404 => format!(
            "未找到 Exchange ActiveSync 端点（HTTP 404），请确认地址：{}",
            guide.default_endpoint_hint
        ),
        405 => "该地址不支持 Exchange ActiveSync POST 协议（HTTP 405）".to_owned(),
        429 => "请求过于频繁（HTTP 429），请稍后再试".to_owned(),
        500..=599 => format!("Exchange 服务器异常（HTTP {code}），请稍后重试"),
        _ => format!("Exchange 服务器返回 HTTP {code}"),
    }
}

fn format_eas_transport_error(provider: CalendarProviderKind, err: &ureq::Error) -> String {
    match err {
        ureq::Error::StatusCode(code) => format_eas_status(provider, *code),
        ureq::Error::Timeout(_) => "连接 Exchange 服务器超时".to_owned(),
        ureq::Error::HostNotFound => "无法解析 Exchange 服务器域名".to_owned(),
        ureq::Error::ConnectionFailed => "无法连接到 Exchange 服务器".to_owned(),
        ureq::Error::Tls(msg) => format!("Exchange TLS 证书校验失败：{msg}"),
        other => format!("Exchange 网络异常：{other}"),
    }
}
