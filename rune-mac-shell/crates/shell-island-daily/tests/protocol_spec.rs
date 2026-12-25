//! Protocol specification tests for `shell-island-daily`:
//! - MS-ASWBXML 1.3 binary encoding/decoding, opaque tokens, truncation, malformed streams, depth cap
//! - Exchange ActiveSync (`eas_wbxml`) endpoint validation, VEVENT conversion (TZ/RRULE/Exceptions),
//!   paginated Sync, nested calendar folders, status-142 Provision handshake, and error mapping
//! - CalDAV discovery (`caldav_discovery`): well-known/trailing-slash/calendars/UUID fallbacks,
//!   redirect loop & cross-origin blocking, Digest stale-nonce retry, multiget fallback, and
//!   multistatus error propagation.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STD;
use shell_island_core::CalendarProviderKind;
use shell_island_daily::{
    CalendarAccountConfig, CalendarAuthKind, IcsParseOptions, PAGE_AIRSYNC, PAGE_AIRSYNC_BASE,
    PAGE_CALENDAR, PAGE_FOLDER_HIERARCHY, PAGE_PROVISION, WbxmlNode, build_caldav_multiget_xml,
    decode_wbxml, eas_item_to_vevent_ics, encode_wbxml, fetch_caldav_account, fetch_eas_calendar,
    resolve_eas_endpoint,
};
use time::{Date, Month, PrimitiveDateTime, Time, UtcOffset};

const TZ_CST: i32 = 8 * 3600;

fn cst_ts(year: i32, month: u8, day: u8, hour: u8, min: u8) -> i64 {
    let date = Date::from_calendar_date(year, Month::try_from(month).unwrap(), day).unwrap();
    let tod = Time::from_hms(hour, min, 0).unwrap();
    PrimitiveDateTime::new(date, tod)
        .assume_offset(UtcOffset::from_whole_seconds(TZ_CST).unwrap())
        .unix_timestamp()
}

fn test_agent() -> ureq::Agent {
    ureq::config::Config::builder()
        .proxy(None)
        .allow_non_standard_methods(true)
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(5)))
        .build()
        .into()
}

fn default_opts(provider: CalendarProviderKind) -> IcsParseOptions {
    IcsParseOptions {
        source: provider,
        source_label: "TestCal".to_owned(),
        accent_rgb: [64, 158, 255],
        default_tz_offset_secs: TZ_CST,
        window_start_unix_secs: cst_ts(2026, 1, 1, 0, 0),
        window_end_unix_secs: cst_ts(2027, 1, 1, 0, 0),
    }
}

#[derive(Clone, Debug)]
struct CapturedHttpRequest {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl CapturedHttpRequest {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

struct MockHttpResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl MockHttpResponse {
    fn ok_xml(xml: impl Into<String>) -> Self {
        Self {
            status: 200,
            headers: vec![("Content-Type".into(), "application/xml; charset=utf-8".into())],
            body: xml.into().into_bytes(),
        }
    }

    fn ok_wbxml(node: &WbxmlNode) -> Self {
        Self {
            status: 200,
            headers: vec![("Content-Type".into(), "application/vnd.ms-sync.wbxml".into())],
            body: encode_wbxml(node),
        }
    }

    fn status_only(status: u16) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    fn redirect(status: u16, location: Option<&str>) -> Self {
        let mut headers = Vec::new();
        if let Some(loc) = location {
            headers.push(("Location".into(), loc.to_owned()));
        }
        Self {
            status,
            headers,
            body: Vec::new(),
        }
    }
}

type HandlerFn = Box<dyn FnMut(&CapturedHttpRequest) -> MockHttpResponse + Send>;

fn spawn_mock_http(
    handlers: Vec<HandlerFn>,
) -> (
    String,
    thread::JoinHandle<Vec<CapturedHttpRequest>>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let addr = listener.local_addr().expect("local addr");
    let queue = Arc::new(Mutex::new(VecDeque::from(handlers)));
    let handle = thread::spawn(move || {
        let mut seen = Vec::new();
        loop {
            let next_handler = { queue.lock().unwrap().pop_front() };
            let Some(mut handler) = next_handler else {
                break;
            };
            let (mut stream, _) = listener.accept().expect("accept");
            let req = read_http_request(&mut stream);
            let resp = handler(&req);
            seen.push(req);

            let reason = match resp.status {
                200 => "OK",
                207 => "Multi-Status",
                301 => "Moved Permanently",
                302 => "Found",
                307 => "Temporary Redirect",
                401 => "Unauthorized",
                403 => "Forbidden",
                404 => "Not Found",
                405 => "Method Not Allowed",
                429 => "Too Many Requests",
                449 => "Retry With",
                503 => "Service Unavailable",
                _ => "Status",
            };
            let mut raw = format!(
                "HTTP/1.1 {} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n",
                resp.status,
                resp.body.len()
            );
            for (k, v) in resp.headers {
                raw.push_str(&format!("{k}: {v}\r\n"));
            }
            raw.push_str("\r\n");
            let _ = stream.write_all(raw.as_bytes());
            let _ = stream.write_all(&resp.body);
            let _ = stream.flush();
        }
        seen
    });
    (format!("http://{addr}"), handle)
}

fn read_http_request(stream: &mut std::net::TcpStream) -> CapturedHttpRequest {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let mut header_end = None;
    let mut content_len = 0usize;

    loop {
        let n = stream.read(&mut chunk).unwrap_or(0);
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if header_end.is_none()
            && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
        {
            header_end = Some(pos + 4);
            let head_str = String::from_utf8_lossy(&buf[..pos]);
            for line in head_str.lines().skip(1) {
                if let Some((k, v)) = line.split_once(':')
                    && k.trim().eq_ignore_ascii_case("content-length")
                {
                    content_len = v.trim().parse::<usize>().unwrap_or(0);
                }
            }
        }
        if let Some(end) = header_end
            && buf.len() >= end + content_len
        {
            break;
        }
    }

    let end = header_end.unwrap_or(buf.len());
    let head = String::from_utf8_lossy(&buf[..end]);
    let mut lines = head.lines();
    let first = lines.next().unwrap_or_default();
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or_default().to_owned();
    let target = parts.next().unwrap_or_default().to_owned();
    let mut headers = Vec::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.push((k.trim().to_owned(), v.trim().to_owned()));
        }
    }
    let body = buf[end..buf.len().min(end + content_len)].to_vec();
    CapturedHttpRequest {
        method,
        target,
        headers,
        body,
    }
}

// ===========================================================================
// Part A: MS-ASWBXML 1.3 binary codec tests
// ===========================================================================

#[test]
fn wbxml_roundtrip_multi_codepage_empty_tags_and_utf8() {
    let tree = WbxmlNode::new(
        PAGE_AIRSYNC,
        0x05,
        "",
        vec![
            WbxmlNode::new(PAGE_AIRSYNC, 0x14, "", Vec::new()), // empty tag (no content bit)
            WbxmlNode::new(
                PAGE_CALENDAR,
                0x26,
                "产品评审 · 日本語 🚀",
                Vec::new(),
            ),
            WbxmlNode::new(
                PAGE_AIRSYNC_BASE,
                0x0a,
                "",
                vec![WbxmlNode::new(
                    PAGE_AIRSYNC_BASE,
                    0x0b,
                    "Meeting notes line 1\nline 2",
                    Vec::new(),
                )],
            ),
            WbxmlNode::new(PAGE_PROVISION, 0x0c, "", Vec::new()),
            WbxmlNode::new(PAGE_FOLDER_HIERARCHY, 0x0a, "8", Vec::new()),
        ],
    );

    let encoded = encode_wbxml(&tree);
    assert_eq!(&encoded[..4], &[0x03, 0x01, 0x6a, 0x00]);
    let decoded = decode_wbxml(&encoded).expect("decode valid wbxml");
    assert_eq!(decoded, tree);
}

#[test]
fn wbxml_decodes_opaque_token_and_concatenated_strings() {
    // Version=1.3 (0x03), PublicId=1, Charset=UTF-8 (0x6a), StringTable=0
    // Element tag 0x05 with content (0x45), OPAQUE (0xc3) len=5 "hello", STR_I (0x03) " world\0", END (0x01)
    let bytes = vec![
        0x03, 0x01, 0x6a, 0x00, 0x45, 0xc3, 0x05, b'h', b'e', b'l', b'l', b'o', 0x03, b' ', b'w',
        b'o', b'r', b'l', b'd', 0x00, 0x01,
    ];
    let node = decode_wbxml(&bytes).expect("decode opaque + str_i");
    assert_eq!(node.page, 0);
    assert_eq!(node.tag, 5);
    assert_eq!(node.value, "hello world");
}

#[test]
fn wbxml_rejects_truncated_malformed_reserved_and_deep_streams() {
    let invalid_cases: &[(&str, Vec<u8>)] = &[
        ("empty", vec![]),
        ("wrong version", vec![0x02, 0x01, 0x6a, 0x00, 0x05]),
        ("wrong public id", vec![0x03, 0x02, 0x6a, 0x00, 0x05]),
        ("wrong charset", vec![0x03, 0x01, 0x04, 0x00, 0x05]),
        ("non-zero string table", vec![0x03, 0x01, 0x6a, 0x01, 0x05]),
        ("truncated header", vec![0x03, 0x01, 0x6a]),
        ("no root element", vec![0x03, 0x01, 0x6a, 0x00]),
        ("multiple root elements", vec![0x03, 0x01, 0x6a, 0x00, 0x05, 0x06]),
        ("truncated switch page", vec![0x03, 0x01, 0x6a, 0x00, 0x00]),
        ("orphan END token", vec![0x03, 0x01, 0x6a, 0x00, 0x01]),
        ("unclosed element", vec![0x03, 0x01, 0x6a, 0x00, 0x45]),
        ("STR_I outside element", vec![0x03, 0x01, 0x6a, 0x00, 0x03, b'a', 0x00]),
        ("STR_I missing NUL", vec![0x03, 0x01, 0x6a, 0x00, 0x45, 0x03, b'a', b'b']),
        ("OPAQUE outside element", vec![0x03, 0x01, 0x6a, 0x00, 0xc3, 0x01, b'x']),
        ("OPAQUE truncated payload", vec![0x03, 0x01, 0x6a, 0x00, 0x45, 0xc3, 0x05, b'a', b'b']),
        ("OPAQUE overlong mb_uint32", vec![0x03, 0x01, 0x6a, 0x00, 0x45, 0xc3, 0xff, 0xff, 0xff, 0xff, 0xff]),
        ("reserved tag < 5", vec![0x03, 0x01, 0x6a, 0x00, 0x04]),
        ("attribute bit set (0x80)", vec![0x03, 0x01, 0x6a, 0x00, 0x85]),
    ];

    for (name, bytes) in invalid_cases {
        assert!(
            decode_wbxml(bytes).is_err(),
            "expected decode_wbxml to reject case: {name}"
        );
    }

    // Deep nesting bomb (>= 64 open elements) must be rejected.
    let mut deep = vec![0x03, 0x01, 0x6a, 0x00];
    deep.extend(std::iter::repeat_n(0x45u8, 65));
    deep.extend(std::iter::repeat_n(0x01u8, 65));
    assert!(decode_wbxml(&deep).is_err());
}

// ===========================================================================
// Part B: EAS endpoint resolution, VEVENT conversion, and paginated sync
// ===========================================================================

#[test]
fn resolve_eas_endpoint_validates_scheme_credentials_and_path() {
    assert_eq!(
        resolve_eas_endpoint("ex.corp.example").unwrap(),
        "https://ex.corp.example/Microsoft-Server-ActiveSync"
    );
    assert_eq!(
        resolve_eas_endpoint("https://ex.corp.example/Microsoft-Server-ActiveSync/").unwrap(),
        "https://ex.corp.example/Microsoft-Server-ActiveSync/"
    );
    assert_eq!(
        resolve_eas_endpoint("http://127.0.0.1:8080").unwrap(),
        "http://127.0.0.1:8080/Microsoft-Server-ActiveSync"
    );
    assert_eq!(
        resolve_eas_endpoint("http://localhost:9000/custom").unwrap(),
        "http://localhost:9000/Microsoft-Server-ActiveSync"
    );
    assert!(resolve_eas_endpoint("   ").is_err());
    assert!(resolve_eas_endpoint("http://mail.example.com").is_err());
    assert!(resolve_eas_endpoint("https://user:pass@mail.example.com").is_err());
    assert!(resolve_eas_endpoint("ftp://mail.example.com").is_err());
}

fn make_windows_tz_b64(bias_mins: i32, std_bias_mins: i32) -> String {
    let mut raw = [0u8; 172];
    raw[0..4].copy_from_slice(&bias_mins.to_le_bytes());
    raw[84..88].copy_from_slice(&std_bias_mins.to_le_bytes());
    BASE64_STD.encode(raw)
}

#[test]
fn eas_item_to_vevent_handles_tz_rrule_exceptions_and_cancelled_items() {
    // 1. Cancelled / declined meeting status (5 or 7) produces empty string.
    let declined = WbxmlNode::new(
        PAGE_AIRSYNC,
        0x1d,
        "",
        vec![
            WbxmlNode::new(PAGE_CALENDAR, 0x18, "7", Vec::new()),
            WbxmlNode::new(PAGE_CALENDAR, 0x27, "20260501T020000Z", Vec::new()),
            WbxmlNode::new(PAGE_CALENDAR, 0x12, "20260501T030000Z", Vec::new()),
        ],
    );
    assert_eq!(eas_item_to_vevent_ics(&declined, "fb-1").unwrap(), "");

    // 2. Recurring event with CST timezone (-480 min bias), monthly last weekday (BYSETPOS=-1),
    //    AirSyncBase body (wins over legacy body), escaped chars, and both cancelled + modified exceptions.
    let tz_cst_b64 = make_windows_tz_b64(-480, 0);
    let item = WbxmlNode::new(
        PAGE_AIRSYNC,
        0x1d,
        "",
        vec![
            WbxmlNode::new(PAGE_CALENDAR, 0x28, "uid-rec-1", Vec::new()),
            WbxmlNode::new(PAGE_CALENDAR, 0x26, "架构评审, 第一组;A\\B", Vec::new()),
            WbxmlNode::new(PAGE_CALENDAR, 0x27, "20260529T020000Z", Vec::new()),
            WbxmlNode::new(PAGE_CALENDAR, 0x12, "20260529T030000Z", Vec::new()),
            WbxmlNode::new(PAGE_CALENDAR, 5, &tz_cst_b64, Vec::new()),
            WbxmlNode::new(PAGE_CALENDAR, 0x17, "Room A, 3F", Vec::new()),
            WbxmlNode::new(
                PAGE_CALENDAR,
                0x38,
                "https://meeting.tencent.com/dm/eas123",
                Vec::new(),
            ),
            WbxmlNode::new(PAGE_CALENDAR, 0x0b, "legacy ignored", Vec::new()),
            WbxmlNode::new(
                PAGE_AIRSYNC_BASE,
                0x0a,
                "",
                vec![WbxmlNode::new(
                    PAGE_AIRSYNC_BASE,
                    0x0b,
                    "Line 1\nLine 2",
                    Vec::new(),
                )],
            ),
            WbxmlNode::new(
                PAGE_CALENDAR,
                0x1b,
                "",
                vec![
                    WbxmlNode::new(PAGE_CALENDAR, 0x1c, "3", Vec::new()), // Monthly Nth
                    WbxmlNode::new(PAGE_CALENDAR, 0x1f, "1", Vec::new()), // INTERVAL=1
                    WbxmlNode::new(PAGE_CALENDAR, 0x20, "32", Vec::new()), // Friday (1<<5)
                    WbxmlNode::new(PAGE_CALENDAR, 0x22, "5", Vec::new()), // Last week -> -1
                    WbxmlNode::new(PAGE_CALENDAR, 0x1e, "4", Vec::new()), // COUNT=4
                ],
            ),
            WbxmlNode::new(
                PAGE_CALENDAR,
                0x14,
                "",
                vec![
                    // Cancelled exception
                    WbxmlNode::new(
                        PAGE_CALENDAR,
                        0x13,
                        "",
                        vec![
                            WbxmlNode::new(PAGE_CALENDAR, 0x16, "20260626T020000Z", Vec::new()),
                            WbxmlNode::new(PAGE_CALENDAR, 0x15, "1", Vec::new()),
                        ],
                    ),
                    // Rescheduled / renamed exception
                    WbxmlNode::new(
                        PAGE_CALENDAR,
                        0x13,
                        "",
                        vec![
                            WbxmlNode::new(PAGE_CALENDAR, 0x16, "20260731T020000Z", Vec::new()),
                            WbxmlNode::new(PAGE_CALENDAR, 0x26, "架构评审(改期)", Vec::new()),
                        ],
                    ),
                ],
            ),
        ],
    );

    let ics = eas_item_to_vevent_ics(&item, "fallback").expect("convert recurring item");
    assert!(ics.contains("SUMMARY:架构评审\\, 第一组\\;A\\\\B\r\n"));
    assert!(ics.contains("DTSTART;TZID=Etc/GMT-8:20260529T100000\r\n"));
    assert!(ics.contains("DESCRIPTION:Line 1\\nLine 2\r\n"));
    assert!(!ics.contains("legacy ignored"));
    assert!(ics.contains("RRULE:FREQ=MONTHLY;INTERVAL=1;COUNT=4;BYDAY=FR;BYSETPOS=-1\r\n"));
    assert!(ics.contains("STATUS:CANCELLED\r\n"));
    assert!(ics.contains("RECURRENCE-ID;TZID=Etc/GMT-8:20260626T100000\r\n"));
    assert!(ics.contains("SUMMARY:架构评审(改期)\r\n"));
    assert!(ics.contains("RECURRENCE-ID;TZID=Etc/GMT-8:20260731T100000\r\n"));

    // 3. Malformed timezone base64 / wrong byte length / unsupported recurrence type are rejected.
    let bad_tz = WbxmlNode::new(
        PAGE_AIRSYNC,
        0x1d,
        "",
        vec![
            WbxmlNode::new(PAGE_CALENDAR, 0x27, "20260501T020000Z", Vec::new()),
            WbxmlNode::new(PAGE_CALENDAR, 0x12, "20260501T030000Z", Vec::new()),
            WbxmlNode::new(PAGE_CALENDAR, 5, "AAAA", Vec::new()),
        ],
    );
    assert!(eas_item_to_vevent_ics(&bad_tz, "bad-tz").is_err());

    let bad_rrule = WbxmlNode::new(
        PAGE_AIRSYNC,
        0x1d,
        "",
        vec![
            WbxmlNode::new(PAGE_CALENDAR, 0x27, "20260501T020000Z", Vec::new()),
            WbxmlNode::new(PAGE_CALENDAR, 0x12, "20260501T030000Z", Vec::new()),
            WbxmlNode::new(
                PAGE_CALENDAR,
                0x1b,
                "",
                vec![WbxmlNode::new(PAGE_CALENDAR, 0x1c, "9", Vec::new())],
            ),
        ],
    );
    assert!(eas_item_to_vevent_ics(&bad_rrule, "bad-rrule").is_err());
}

fn folder_sync_response(folders: &[(&str, &str, &str)]) -> WbxmlNode {
    let adds = folders
        .iter()
        .map(|(id, parent, kind)| {
            WbxmlNode::new(
                PAGE_FOLDER_HIERARCHY,
                0x0f,
                "",
                vec![
                    WbxmlNode::new(PAGE_FOLDER_HIERARCHY, 8, id, Vec::new()),
                    WbxmlNode::new(PAGE_FOLDER_HIERARCHY, 9, parent, Vec::new()),
                    WbxmlNode::new(PAGE_FOLDER_HIERARCHY, 0x0a, kind, Vec::new()),
                ],
            )
        })
        .collect();
    WbxmlNode::new(
        PAGE_FOLDER_HIERARCHY,
        0x16,
        "",
        vec![
            WbxmlNode::new(PAGE_FOLDER_HIERARCHY, 0x0c, "1", Vec::new()),
            WbxmlNode::new(PAGE_FOLDER_HIERARCHY, 0x0e, "", adds),
        ],
    )
}

fn sync_page_response(sync_key: &str, more: bool, commands: Vec<WbxmlNode>) -> WbxmlNode {
    let mut fields = vec![
        WbxmlNode::new(PAGE_AIRSYNC, 0x0b, sync_key, Vec::new()),
        WbxmlNode::new(PAGE_AIRSYNC, 0x0e, "1", Vec::new()),
    ];
    if more {
        fields.push(WbxmlNode::new(PAGE_AIRSYNC, 0x14, "", Vec::new()));
    }
    if !commands.is_empty() {
        fields.push(WbxmlNode::new(PAGE_AIRSYNC, 0x16, "", commands));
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

fn calendar_add_cmd(server_id: &str, uid: &str, summary: &str, start: &str, end: &str) -> WbxmlNode {
    WbxmlNode::new(
        PAGE_AIRSYNC,
        7,
        "",
        vec![
            WbxmlNode::new(PAGE_AIRSYNC, 0x0d, server_id, Vec::new()),
            WbxmlNode::new(
                PAGE_AIRSYNC,
                0x1d,
                "",
                vec![
                    WbxmlNode::new(PAGE_CALENDAR, 0x28, uid, Vec::new()),
                    WbxmlNode::new(PAGE_CALENDAR, 0x26, summary, Vec::new()),
                    WbxmlNode::new(PAGE_CALENDAR, 0x27, start, Vec::new()),
                    WbxmlNode::new(PAGE_CALENDAR, 0x12, end, Vec::new()),
                ],
            ),
        ],
    )
}

fn provision_ok_node(policy_key: &str) -> WbxmlNode {
    WbxmlNode::new(
        PAGE_PROVISION,
        5,
        "",
        vec![
            WbxmlNode::new(PAGE_PROVISION, 0x0b, "1", Vec::new()),
            WbxmlNode::new(
                PAGE_PROVISION,
                6,
                "",
                vec![WbxmlNode::new(
                    PAGE_PROVISION,
                    7,
                    "",
                    vec![
                        WbxmlNode::new(PAGE_PROVISION, 0x0b, "1", Vec::new()),
                        WbxmlNode::new(PAGE_PROVISION, 9, policy_key, Vec::new()),
                    ],
                )],
            ),
        ],
    )
}

#[test]
fn eas_paginated_sync_nested_folders_delete_softdelete_and_status142_provision() {
    // 1. FolderSync returns status 142 (requires Provision), then succeeds with:
    //    mail folder (type 2), root calendar (type 8), nested sub-calendar (type 1 under root 8).
    // 2. Sync root calendar across 3 pages: initial key 0->1, page1 Add A & B (MoreAvailable),
    //    page2 Change A & Delete(9) B & Add C, plus nested calendar SoftDelete(0x21) test.
    let (base, server) = spawn_mock_http(vec![
        // FolderSync -> status 142 triggers Provision
        Box::new(|_| {
            MockHttpResponse::ok_wbxml(&WbxmlNode::new(
                PAGE_FOLDER_HIERARCHY,
                0x16,
                "",
                vec![WbxmlNode::new(PAGE_FOLDER_HIERARCHY, 0x0c, "142", Vec::new())],
            ))
        }),
        // Provision step 1 -> temp-key
        Box::new(|req| {
            assert!(req.target.contains("Cmd=Provision"));
            let decoded = decode_wbxml(&req.body).expect("valid provision wbxml");
            assert_eq!(decoded.page, PAGE_PROVISION);
            MockHttpResponse::ok_wbxml(&provision_ok_node("temp-key-142"))
        }),
        // Provision step 2 -> final-key
        Box::new(|req| {
            assert_eq!(req.header("x-ms-policykey"), Some("temp-key-142"));
            let decoded = decode_wbxml(&req.body).expect("valid provision ack wbxml");
            assert_eq!(decoded.page, PAGE_PROVISION);
            MockHttpResponse::ok_wbxml(&provision_ok_node("final-key-142"))
        }),
        // Retried FolderSync with final-key
        Box::new(|req| {
            assert_eq!(req.header("x-ms-policykey"), Some("final-key-142"));
            MockHttpResponse::ok_wbxml(&folder_sync_response(&[
                ("mail-1", "0", "2"),
                ("cal-root", "0", "8"),
                ("cal-nested", "cal-root", "1"),
            ]))
        }),
        // Sync cal-root initial (0 -> 1)
        Box::new(|_| MockHttpResponse::ok_wbxml(&sync_page_response("1", false, Vec::new()))),
        // Sync cal-root page 1 (1 -> 2, MoreAvailable)
        Box::new(|_| {
            MockHttpResponse::ok_wbxml(&sync_page_response(
                "2",
                true,
                vec![
                    calendar_add_cmd(
                        "s1",
                        "u1",
                        "旧标题",
                        "20260401T020000Z",
                        "20260401T030000Z",
                    ),
                    calendar_add_cmd(
                        "s2",
                        "u2",
                        "将被删除",
                        "20260402T020000Z",
                        "20260402T030000Z",
                    ),
                ],
            ))
        }),
        // Sync cal-root page 2 (2 -> 3, final): Change s1, Delete s2
        Box::new(|_| {
            let change_s1 = WbxmlNode::new(
                PAGE_AIRSYNC,
                8,
                "",
                vec![
                    WbxmlNode::new(PAGE_AIRSYNC, 0x0d, "s1", Vec::new()),
                    WbxmlNode::new(
                        PAGE_AIRSYNC,
                        0x1d,
                        "",
                        vec![
                            WbxmlNode::new(PAGE_CALENDAR, 0x28, "u1", Vec::new()),
                            WbxmlNode::new(PAGE_CALENDAR, 0x26, "更新后的会议", Vec::new()),
                            WbxmlNode::new(PAGE_CALENDAR, 0x27, "20260401T020000Z", Vec::new()),
                            WbxmlNode::new(PAGE_CALENDAR, 0x12, "20260401T030000Z", Vec::new()),
                        ],
                    ),
                ],
            );
            let delete_s2 = WbxmlNode::new(
                PAGE_AIRSYNC,
                9,
                "",
                vec![WbxmlNode::new(PAGE_AIRSYNC, 0x0d, "s2", Vec::new())],
            );
            MockHttpResponse::ok_wbxml(&sync_page_response("3", false, vec![change_s1, delete_s2]))
        }),
        // Sync cal-nested initial (0 -> 10)
        Box::new(|_| MockHttpResponse::ok_wbxml(&sync_page_response("10", false, Vec::new()))),
        // Sync cal-nested page 1 (10 -> 11): Add s3 + Add s4 + SoftDelete s4
        Box::new(|_| {
            let soft_del_s4 = WbxmlNode::new(
                PAGE_AIRSYNC,
                0x21,
                "",
                vec![WbxmlNode::new(PAGE_AIRSYNC, 0x0d, "s4", Vec::new())],
            );
            MockHttpResponse::ok_wbxml(&sync_page_response(
                "11",
                false,
                vec![
                    calendar_add_cmd(
                        "s3",
                        "u3",
                        "嵌套子日历会议",
                        "20260405T060000Z",
                        "20260405T070000Z",
                    ),
                    calendar_add_cmd(
                        "s4",
                        "u4",
                        "软删除会议",
                        "20260406T060000Z",
                        "20260406T070000Z",
                    ),
                    soft_del_s4,
                ],
            ))
        }),
    ]);

    let account = CalendarAccountConfig {
        id: "eas-1".into(),
        provider: CalendarProviderKind::ExchangeActiveSync,
        label: "Exchange".into(),
        endpoint_url: base,
        auth: CalendarAuthKind::Basic {
            username: "alice@corp.local".into(),
            password: "secret".into(),
        },
        accent_rgb: [0, 120, 212],
        enabled: true,
    };

    let events = fetch_eas_calendar(&test_agent(), &account, &default_opts(CalendarProviderKind::ExchangeActiveSync))
        .expect("eas sync ok");
    let seen = server.join().unwrap();
    assert_eq!(seen.len(), 9);
    let titles: Vec<&str> = events.iter().map(|e| e.title.as_str()).collect();
    assert_eq!(titles, vec!["更新后的会议", "嵌套子日历会议"]);
}

#[test]
fn eas_rejects_stalled_sync_key_no_calendar_folders_and_http_errors() {
    // 1. Stalled SyncKey with MoreAvailable aborts immediately.
    let (base1, srv1) = spawn_mock_http(vec![
        Box::new(|_| MockHttpResponse::ok_wbxml(&folder_sync_response(&[("cal", "0", "8")]))),
        Box::new(|_| MockHttpResponse::ok_wbxml(&sync_page_response("1", false, Vec::new()))),
        Box::new(|_| MockHttpResponse::ok_wbxml(&sync_page_response("1", true, Vec::new()))),
    ]);
    let acc1 = CalendarAccountConfig {
        id: "eas-stall".into(),
        provider: CalendarProviderKind::ExchangeActiveSync,
        label: "Exchange".into(),
        endpoint_url: base1,
        auth: CalendarAuthKind::None,
        accent_rgb: [0, 0, 0],
        enabled: true,
    };
    assert!(fetch_eas_calendar(&test_agent(), &acc1, &default_opts(CalendarProviderKind::ExchangeActiveSync)).is_err());
    assert_eq!(srv1.join().unwrap().len(), 3);

    // 2. WeCom with no calendar folders returns dedicated guidance message.
    let (base2, srv2) = spawn_mock_http(vec![Box::new(|_| {
        MockHttpResponse::ok_wbxml(&folder_sync_response(&[("inbox", "0", "2")]))
    })]);
    let acc2 = CalendarAccountConfig {
        provider: CalendarProviderKind::WeCom,
        endpoint_url: base2,
        ..acc1.clone()
    };
    let err2 = fetch_eas_calendar(&test_agent(), &acc2, &default_opts(CalendarProviderKind::WeCom))
        .unwrap_err();
    assert!(err2.contains("企业微信未返回可同步的日历"));
    assert_eq!(srv2.join().unwrap().len(), 1);

    // 3. HTTP 401/403/405/429/503 map to localized actionable errors.
    for (code, expected) in [
        (401, "401"),
        (403, "403"),
        (405, "405"),
        (429, "429"),
        (503, "503"),
    ] {
        let (base, srv) = spawn_mock_http(vec![Box::new(move |_| MockHttpResponse::status_only(code))]);
        let acc = CalendarAccountConfig {
            endpoint_url: base,
            ..acc1.clone()
        };
        let err = fetch_eas_calendar(&test_agent(), &acc, &default_opts(CalendarProviderKind::ExchangeActiveSync))
            .unwrap_err();
        assert!(err.contains(expected), "status {code} gave: {err}");
        let _ = srv.join().unwrap();
    }
}

// ===========================================================================
// Part C: CalDAV discovery, redirects, Digest stale retry, and multiget fallback
// ===========================================================================

#[test]
fn caldav_multiget_xml_escapes_special_characters() {
    let xml = build_caldav_multiget_xml(&[
        "/cal/a&b.ics".to_owned(),
        "/cal/<tag>.ics".to_owned(),
    ]);
    assert!(xml.contains("<d:href>/cal/a&amp;b.ics</d:href>"));
    assert!(xml.contains("<d:href>/cal/&lt;tag&gt;.ics</d:href>"));
    assert!(xml.contains("<c:calendar-data/>"));
}

#[test]
fn caldav_well_known_redirect_discovery_filters_vtodo_and_fetches_vevent() {
    let principal_xml = r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:">
  <d:response>
    <d:href>/dav/</d:href>
    <d:propstat>
      <d:prop>
        <d:current-user-principal><d:href>/principals/alice/</d:href></d:current-user-principal>
      </d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
</d:multistatus>"#;

    let home_xml = r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:response>
    <d:href>/principals/alice/</d:href>
    <d:propstat>
      <d:prop>
        <c:calendar-home-set><d:href>/calendars/alice/</d:href></c:calendar-home-set>
      </d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
</d:multistatus>"#;

    let collections_xml = r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:response>
    <d:href>/calendars/alice/tasks/</d:href>
    <d:propstat>
      <d:prop>
        <d:resourcetype><d:collection/><c:calendar/></d:resourcetype>
        <c:supported-calendar-component-set><c:comp name="VTODO"/></c:supported-calendar-component-set>
      </d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
  <d:response>
    <d:href>/calendars/alice/work/</d:href>
    <d:propstat>
      <d:prop>
        <d:resourcetype><d:collection/><c:calendar/></d:resourcetype>
        <c:supported-calendar-component-set><c:comp name="VEVENT"/></c:supported-calendar-component-set>
      </d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
</d:multistatus>"#;

    let report_xml = r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:response>
    <d:href>/calendars/alice/work/e1.ics</d:href>
    <d:propstat>
      <d:prop>
        <c:calendar-data>BEGIN:VCALENDAR
VERSION:2.0
BEGIN:VEVENT
UID:wk-1
SUMMARY:WellKnown发现会议
DTSTART:20260510T020000Z
DTEND:20260510T030000Z
END:VEVENT
END:VCALENDAR</c:calendar-data>
      </d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
</d:multistatus>"#;

    let (base, server) = spawn_mock_http(vec![
        // 1. Root PROPFIND "/" -> 404 (skippable, triggers /.well-known/caldav)
        Box::new(|req| {
            assert_eq!(req.method, "PROPFIND");
            assert_eq!(req.target, "/");
            MockHttpResponse::status_only(404)
        }),
        // 2. /.well-known/caldav -> 301 redirect to /dav/
        Box::new(|req| {
            assert_eq!(req.target, "/.well-known/caldav");
            MockHttpResponse::redirect(301, Some("/dav/"))
        }),
        // 3. /dav/ -> current-user-principal
        Box::new(move |req| {
            assert_eq!(req.target, "/dav/");
            MockHttpResponse::ok_xml(principal_xml)
        }),
        // 4. /principals/alice/ -> calendar-home-set
        Box::new(move |req| {
            assert_eq!(req.target, "/principals/alice/");
            MockHttpResponse::ok_xml(home_xml)
        }),
        // 5. /calendars/alice/ -> 1 VTODO collection (ignored) + 1 VEVENT collection
        Box::new(move |req| {
            assert_eq!(req.target, "/calendars/alice/");
            MockHttpResponse::ok_xml(collections_xml)
        }),
        // 6. REPORT /calendars/alice/work/ -> calendar-data
        Box::new(move |req| {
            assert_eq!(req.method, "REPORT");
            assert_eq!(req.target, "/calendars/alice/work/");
            MockHttpResponse::ok_xml(report_xml)
        }),
    ]);

    let account = CalendarAccountConfig {
        id: "caldav-1".into(),
        provider: CalendarProviderKind::CalDav,
        label: "CalDAV".into(),
        endpoint_url: format!("{base}/"),
        auth: CalendarAuthKind::None,
        accent_rgb: [100, 120, 255],
        enabled: true,
    };

    let events = fetch_caldav_account(
        &test_agent(),
        &account,
        &format!("{base}/"),
        &default_opts(CalendarProviderKind::CalDav),
    )
    .expect("caldav discovery ok");
    let seen = server.join().unwrap();
    assert_eq!(seen.len(), 6);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].title, "WellKnown发现会议");
}

#[test]
fn caldav_trailing_slash_retry_and_uuid_heuristic_discovery() {
    let uuid_listing = r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:">
  <d:response><d:href>/u/</d:href></d:response>
  <d:response><d:href>/u/550e8400-e29b-41d4-a716-446655440000/</d:href></d:response>
</d:multistatus>"#;

    let report_xml = r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:response>
    <d:href>/u/550e8400-e29b-41d4-a716-446655440000/item.ics</d:href>
    <d:propstat>
      <d:prop>
        <c:calendar-data>BEGIN:VCALENDAR
VERSION:2.0
BEGIN:VEVENT
UID:uuid-ev-1
SUMMARY:UUID启发式日历
DTSTART:20260601T020000Z
DTEND:20260601T030000Z
END:VEVENT
END:VCALENDAR</c:calendar-data>
      </d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
</d:multistatus>"#;

    let (base, server) = spawn_mock_http(vec![
        // /u without slash -> 404 triggers /u/ retry
        Box::new(|req| {
            assert_eq!(req.target, "/u");
            MockHttpResponse::status_only(404)
        }),
        // /u/ returns UUID child without explicit <calendar/> resourcetype
        Box::new(move |req| {
            assert_eq!(req.target, "/u/");
            MockHttpResponse::ok_xml(uuid_listing)
        }),
        // REPORT on discovered UUID collection
        Box::new(move |req| {
            assert_eq!(req.method, "REPORT");
            assert_eq!(req.target, "/u/550e8400-e29b-41d4-a716-446655440000/");
            MockHttpResponse::ok_xml(report_xml)
        }),
    ]);

    let account = CalendarAccountConfig {
        id: "caldav-uuid".into(),
        provider: CalendarProviderKind::CalDav,
        label: "CalDAV".into(),
        endpoint_url: format!("{base}/u"),
        auth: CalendarAuthKind::None,
        accent_rgb: [0, 0, 0],
        enabled: true,
    };

    let events = fetch_caldav_account(
        &test_agent(),
        &account,
        &format!("{base}/u"),
        &default_opts(CalendarProviderKind::CalDav),
    )
    .expect("trailing slash + uuid heuristic");
    assert_eq!(server.join().unwrap().len(), 3);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].title, "UUID启发式日历");
}

#[test]
fn caldav_rejects_cross_origin_missing_location_and_redirect_loops() {
    let base_account = |url: String| CalendarAccountConfig {
        id: "redir".into(),
        provider: CalendarProviderKind::CalDav,
        label: "CalDAV".into(),
        endpoint_url: url,
        auth: CalendarAuthKind::None,
        accent_rgb: [0, 0, 0],
        enabled: true,
    };

    // 1. Cross-origin redirect blocked.
    let (base1, srv1) = spawn_mock_http(vec![Box::new(|_| {
        MockHttpResponse::redirect(302, Some("https://evil.example.com/cal/"))
    })]);
    let err1 = fetch_caldav_account(
        &test_agent(),
        &base_account(format!("{base1}/cal/")),
        &format!("{base1}/cal/"),
        &default_opts(CalendarProviderKind::CalDav),
    )
    .unwrap_err();
    assert!(err1.contains("不可信的重定向"));
    assert_eq!(srv1.join().unwrap().len(), 1);

    // 2. Redirect missing Location header rejected.
    let (base2, srv2) = spawn_mock_http(vec![Box::new(|_| MockHttpResponse::redirect(302, None))]);
    let err2 = fetch_caldav_account(
        &test_agent(),
        &base_account(format!("{base2}/cal/")),
        &format!("{base2}/cal/"),
        &default_opts(CalendarProviderKind::CalDav),
    )
    .unwrap_err();
    assert!(err2.contains("Location"));
    assert_eq!(srv2.join().unwrap().len(), 1);

    // 3. Exceeding MAX_REDIRECTS (3) aborts.
    let (base3, srv3) = spawn_mock_http(vec![
        Box::new(|_| MockHttpResponse::redirect(307, Some("/r1/"))),
        Box::new(|_| MockHttpResponse::redirect(307, Some("/r2/"))),
        Box::new(|_| MockHttpResponse::redirect(307, Some("/r3/"))),
        Box::new(|_| MockHttpResponse::redirect(307, Some("/r4/"))),
    ]);
    let err3 = fetch_caldav_account(
        &test_agent(),
        &base_account(format!("{base3}/r0/")),
        &format!("{base3}/r0/"),
        &default_opts(CalendarProviderKind::CalDav),
    )
    .unwrap_err();
    assert!(err3.contains("307") || err3.contains("重定向"));
    assert_eq!(srv3.join().unwrap().len(), 4);

    // 4. Embedded credentials in endpoint URL rejected before any network call.
    let err4 = fetch_caldav_account(
        &test_agent(),
        &base_account("https://user:pass@cal.example.com/".into()),
        "https://user:pass@cal.example.com/",
        &default_opts(CalendarProviderKind::CalDav),
    )
    .unwrap_err();
    assert!(err4.contains("凭据"));
}

#[test]
fn caldav_multistatus_403_and_invalid_xml_and_digest_stale_nonce_retry() {
    let cal_xml = r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:response>
    <d:href>/cal/</d:href>
    <d:propstat>
      <d:prop><d:resourcetype><d:collection/><c:calendar/></d:resourcetype></d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
</d:multistatus>"#;

    // 1. Multistatus embedded 403 propagates as HTTP 403 error instead of empty success.
    let forbidden_ms = r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:">
  <d:response>
    <d:href>/cal/secret.ics</d:href>
    <d:propstat><d:status>HTTP/1.1 403 Forbidden</d:status></d:propstat>
  </d:response>
</d:multistatus>"#;
    let (base1, srv1) = spawn_mock_http(vec![
        Box::new(move |_| MockHttpResponse::ok_xml(cal_xml)),
        Box::new(move |_| MockHttpResponse::ok_xml(forbidden_ms)),
    ]);
    let acc1 = CalendarAccountConfig {
        id: "ms-403".into(),
        provider: CalendarProviderKind::CalDav,
        label: "CalDAV".into(),
        endpoint_url: format!("{base1}/cal/"),
        auth: CalendarAuthKind::None,
        accent_rgb: [0, 0, 0],
        enabled: true,
    };
    let err1 = fetch_caldav_account(
        &test_agent(),
        &acc1,
        &format!("{base1}/cal/"),
        &default_opts(CalendarProviderKind::CalDav),
    )
    .unwrap_err();
    assert!(err1.contains("403"));
    assert_eq!(srv1.join().unwrap().len(), 2);

    // 2. Non-multistatus HTML response rejected cleanly.
    let (base2, srv2) = spawn_mock_http(vec![
        Box::new(move |_| MockHttpResponse::ok_xml(cal_xml)),
        Box::new(|_| MockHttpResponse::ok_xml("<html><body>Login Required</body></html>")),
    ]);
    let err2 = fetch_caldav_account(
        &test_agent(),
        &acc1,
        &format!("{base2}/cal/"),
        &default_opts(CalendarProviderKind::CalDav),
    )
    .unwrap_err();
    assert!(err2.contains("multistatus"));
    assert_eq!(srv2.join().unwrap().len(), 2);

    // 3. Digest auth with stale=true second nonce challenge succeeds on retry.
    let report_ok = r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:response>
    <d:href>/cal/ok.ics</d:href>
    <d:propstat>
      <d:prop>
        <c:calendar-data>BEGIN:VCALENDAR
VERSION:2.0
BEGIN:VEVENT
UID:digest-stale-1
SUMMARY:Digest刷新Nonce成功
DTSTART:20260701T020000Z
DTEND:20260701T030000Z
END:VEVENT
END:VCALENDAR</c:calendar-data>
      </d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
</d:multistatus>"#;

    let (base3, srv3) = spawn_mock_http(vec![
        // Initial PROPFIND -> 401 Digest nonce1
        Box::new(|_| MockHttpResponse {
            status: 401,
            headers: vec![(
                "WWW-Authenticate".into(),
                r#"Digest realm="cal", nonce="nonce-1", qop="auth", algorithm=SHA-256"#.into(),
            )],
            body: Vec::new(),
        }),
        // Retry with nonce1 -> 401 stale=true nonce2
        Box::new(|req| {
            let auth = req.header("authorization").unwrap_or_default();
            assert!(auth.contains("nonce=\"nonce-1\""));
            MockHttpResponse {
                status: 401,
                headers: vec![(
                    "WWW-Authenticate".into(),
                    r#"Digest realm="cal", nonce="nonce-2", qop="auth", algorithm=SHA-256, stale=true"#
                        .into(),
                )],
                body: Vec::new(),
            }
        }),
        // Retry with nonce2 -> 200 calendar collection
        Box::new(move |req| {
            let auth = req.header("authorization").unwrap_or_default();
            assert!(auth.contains("nonce=\"nonce-2\""));
            MockHttpResponse::ok_xml(cal_xml)
        }),
        // REPORT -> 401 Digest nonce3 (since origin is known_digest, skips Basic on first hit)
        Box::new(|req| {
            assert!(req.header("authorization").is_none());
            MockHttpResponse {
                status: 401,
                headers: vec![(
                    "WWW-Authenticate".into(),
                    r#"Digest realm="cal", nonce="nonce-3", qop="auth", algorithm=SHA-256"#.into(),
                )],
                body: Vec::new(),
            }
        }),
        // REPORT retry -> 200 events
        Box::new(move |req| {
            let auth = req.header("authorization").unwrap_or_default();
            assert!(auth.contains("nonce=\"nonce-3\""));
            MockHttpResponse::ok_xml(report_ok)
        }),
    ]);

    let digest_acc = CalendarAccountConfig {
        id: "digest-1".into(),
        provider: CalendarProviderKind::CalDav,
        label: "CalDAV".into(),
        endpoint_url: format!("{base3}/cal/"),
        auth: CalendarAuthKind::Basic {
            username: "bob".into(),
            password: "pw".into(),
        },
        accent_rgb: [0, 0, 0],
        enabled: true,
    };
    let events = fetch_caldav_account(
        &test_agent(),
        &digest_acc,
        &format!("{base3}/cal/"),
        &default_opts(CalendarProviderKind::CalDav),
    )
    .expect("digest stale retry ok");
    assert_eq!(srv3.join().unwrap().len(), 5);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].title, "Digest刷新Nonce成功");
}

#[test]
fn caldav_partial_collection_failure_degrades_gracefully_and_rejects_cross_origin_href() {
    let two_cals = r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:response>
    <d:href>/cals/bad/</d:href>
    <d:propstat>
      <d:prop><d:resourcetype><d:collection/><c:calendar/></d:resourcetype></d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
  <d:response>
    <d:href>/cals/good/</d:href>
    <d:propstat>
      <d:prop><d:resourcetype><d:collection/><c:calendar/></d:resourcetype></d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
</d:multistatus>"#;

    let cross_origin_item = r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:">
  <d:response>
    <d:href>https://evil.example.com/steal.ics</d:href>
    <d:propstat><d:status>HTTP/1.1 200 OK</d:status></d:propstat>
  </d:response>
</d:multistatus>"#;

    let good_report = r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
  <d:response>
    <d:href>/cals/good/ok.ics</d:href>
    <d:propstat>
      <d:prop>
        <c:calendar-data>BEGIN:VCALENDAR
VERSION:2.0
BEGIN:VEVENT
UID:good-1
SUMMARY:可用日历降级成功
DTSTART:20260801T020000Z
DTEND:20260801T030000Z
END:VEVENT
END:VCALENDAR</c:calendar-data>
      </d:prop>
      <d:status>HTTP/1.1 200 OK</d:status>
    </d:propstat>
  </d:response>
</d:multistatus>"#;

    let (base, srv) = spawn_mock_http(vec![
        Box::new(move |_| MockHttpResponse::ok_xml(two_cals)),
        // /cals/bad/ returns cross-origin href -> rejected for this collection only
        Box::new(move |_| MockHttpResponse::ok_xml(cross_origin_item)),
        // /cals/good/ succeeds -> overall sync degrades gracefully and returns its events
        Box::new(move |_| MockHttpResponse::ok_xml(good_report)),
    ]);

    let acc = CalendarAccountConfig {
        id: "partial".into(),
        provider: CalendarProviderKind::CalDav,
        label: "CalDAV".into(),
        endpoint_url: format!("{base}/cals/"),
        auth: CalendarAuthKind::None,
        accent_rgb: [0, 0, 0],
        enabled: true,
    };
    let events = fetch_caldav_account(
        &test_agent(),
        &acc,
        &format!("{base}/cals/"),
        &default_opts(CalendarProviderKind::CalDav),
    )
    .expect("partial collection failure should degrade gracefully");
    assert_eq!(srv.join().unwrap().len(), 3);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].title, "可用日历降级成功");
}
