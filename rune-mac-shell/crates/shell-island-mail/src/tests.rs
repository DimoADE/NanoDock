//! Comprehensive unit tests for `shell-island-mail`.

use std::fs;
use std::io::{Cursor, Read, Write};
use std::sync::Arc;

use base64::Engine as _;
use shell_island_core::{
    CalendarProviderKind, IslandAction, IslandAlertKind, IslandModuleId, IslandServiceProvider,
    MailAccountConfig, MailAction, MailFilterMode, MailProviderKind, OtpCard,
};

use crate::imap_client::{
    IdleEvent, ImapError, ImapSession, ProxyConfig, default_trash_mailbox,
    detect_unsupported_outlook, resolve_host_port,
};
use crate::otp::{OtpAutoHidePolicy, OtpPrivacyManager, display_otp_code, extract_otp};
use crate::parser::{
    decode_rfc2047, parse_ics_invites, parse_rfc822_message, sanitize_html_to_paragraphs,
};
use crate::service::{
    DEFAULT_ACCOUNTS_FILE_NAME, MAX_CACHED_MESSAGES, MailService, default_accounts_storage_path,
};
use crate::vault::{MemoryVault, SecretVault, VAULT_TARGET_PREFIX, credential_target_name};

struct MockImapStream {
    incoming: Cursor<Vec<u8>>,
    outgoing: Vec<u8>,
}

impl MockImapStream {
    fn new(server_script: &str) -> Self {
        Self {
            incoming: Cursor::new(server_script.as_bytes().to_vec()),
            outgoing: Vec::new(),
        }
    }

    fn sent_text(&self) -> String {
        String::from_utf8_lossy(&self.outgoing).into_owned()
    }
}

impl Read for MockImapStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.incoming.read(buf)
    }
}

impl Write for MockImapStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.outgoing.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn vault_memory_roundtrip_and_target_prefix() {
    let vault = MemoryVault::new();
    assert_eq!(
        credential_target_name("acc-qq-1"),
        format!("{VAULT_TARGET_PREFIX}acc-qq-1")
    );
    assert!(vault.is_empty());

    vault
        .store_secret("acc-qq-1", "123456@qq.com", "auth-code-xyz")
        .expect("store secret");
    assert_eq!(vault.len(), 1);
    assert_eq!(
        vault.read_secret("acc-qq-1").expect("read secret"),
        Some("auth-code-xyz".to_owned())
    );

    vault.delete_secret("acc-qq-1").expect("delete secret");
    assert_eq!(vault.read_secret("acc-qq-1").expect("read deleted"), None);
    assert!(vault.is_empty());

    assert!(vault.store_secret("   ", "u", "s").is_err());
}

#[test]
fn otp_extraction_zh_en_and_alphanumeric() {
    assert_eq!(
        extract_otp("登录提醒", "您的验证码是 482910，5分钟内有效，请勿泄露。"),
        Some("482910".to_owned())
    );
    assert_eq!(
        extract_otp("GitHub", "Your verification code is: 930174."),
        Some("930174".to_owned())
    );
    assert_eq!(
        extract_otp("安全提醒", "动态码\n\n883214\n有效期10分钟"),
        Some("883214".to_owned())
    );
    assert_eq!(
        extract_otp("Login", "742819 is your one-time passcode for Acme."),
        Some("742819".to_owned())
    );
    assert_eq!(
        extract_otp("安全码通知", "本次安全码：A7K9P2（请勿转发他人）"),
        Some("A7K9P2".to_owned())
    );
    assert_eq!(
        extract_otp("校验码", "您的校验码为 123-456"),
        Some("123456".to_owned())
    );
}

#[test]
fn otp_extraction_rejects_years_dates_money_orders_and_urls() {
    // No OTP context keyword at all: must never match invoice numbers, amounts, or dates.
    assert_eq!(
        extract_otp(
            "消费账单",
            "订单号 884210 已支付 ¥1280 元，日期 2026-04-18，客服电话 40082088。"
        ),
        None
    );

    // Mixed invoice + OTP message must skip order number, currency amount, and date, picking only real OTP.
    assert_eq!(
        extract_otp(
            "支付校验通知",
            "您的登录验证码通知：订单号 884210，日期 2026-04-18，消费金额 ¥2026，验证码：651904，请于15分钟内使用。"
        ),
        Some("651904".to_owned())
    );

    // Copyright year without an actual code.
    assert_eq!(
        extract_otp(
            "Login code expired",
            "Copyright 2026 Example Corp. Your login code has expired."
        ),
        None
    );

    // Numeric segment embedded inside a URL must be ignored.
    assert_eq!(
        extract_otp(
            "Verification code",
            "Open https://example.com/verify/654321 to continue."
        ),
        None
    );

    // Backward code after currency clause in earlier sentence must still succeed.
    assert_eq!(
        extract_otp("交易确认", "您消费了 ¥1200，591824 是您的验证码"),
        Some("591824".to_owned())
    );
}

#[test]
fn otp_auto_hide_countdown_and_reveal_reset() {
    let mut mgr = OtpPrivacyManager::new(OtpAutoHidePolicy::Secs30);
    mgr.activate(OtpCard {
        mail_id: "acc1:10".to_owned(),
        account_id: "acc1".to_owned(),
        code: "482910".to_owned(),
        sender: "GitHub".to_owned(),
        subject: "Verification code".to_owned(),
        received_unix_secs: 1_700_000_000,
        auto_hide_remaining_secs: 0,
        masked: true,
    });

    let card = mgr.active_card().expect("active card");
    assert!(!card.masked);
    assert_eq!(card.auto_hide_remaining_secs, 30);
    assert_eq!(display_otp_code(&card), "482910");

    assert!(mgr.tick(20));
    let mid = mgr.active_card().expect("mid card");
    assert!(!mid.masked);
    assert_eq!(mid.auto_hide_remaining_secs, 10);

    assert!(mgr.tick(15));
    let hidden = mgr.active_card().expect("hidden card");
    assert!(hidden.masked);
    assert_eq!(hidden.auto_hide_remaining_secs, 0);
    assert_eq!(display_otp_code(&hidden), "••••••");

    // Reveal with wrong mail_id does nothing; matching mail_id unmasks and resets timer.
    assert!(!mgr.reveal("acc1:999"));
    assert!(mgr.active_card().expect("still hidden").masked);

    mgr.set_policy(OtpAutoHidePolicy::Secs300);
    assert!(mgr.reveal("acc1:10"));
    let revealed = mgr.active_card().expect("revealed card");
    assert!(!revealed.masked);
    assert_eq!(revealed.auto_hide_remaining_secs, 300);
}

#[test]
fn rfc2047_decodes_base64_and_quoted_printable_headers() {
    let b64_zh = base64::engine::general_purpose::STANDARD.encode("【纳米岛】登录验证码");
    let subject_b64 = format!("=?UTF-8?B?{b64_zh}?=  =?UTF-8?B?{}?=", base64::engine::general_purpose::STANDARD.encode("提醒"));
    assert_eq!(decode_rfc2047(&subject_b64), "【纳米岛】登录验证码提醒");

    let subject_qp = "=?UTF-8?Q?Hello_World_=E4=BD=A0=E5=A5=BD?=";
    assert_eq!(decode_rfc2047(subject_qp), "Hello World 你好");

    let latin1_qp = "=?ISO-8859-1?Q?Caf=E9_Meeting?=";
    assert_eq!(decode_rfc2047(latin1_qp), "Café Meeting");
}

#[test]
fn html_sanitizer_strips_remote_images_preserves_alt_and_extracts_https_links() {
    let html = r#"
        <html>
          <head><style>.hidden { display: none; }</style></head>
          <body>
            <script>alert('xss')</script>
            <h1>安全登录通知</h1>
            <p>您的验证码为 <b>739204</b> &amp; 5分钟内有效。</p>
            <img src="https://tracker.evil.example/open.gif?id=999" alt="" width="1" height="1" />
            <img src="https://tracker.evil.example/pixel.png" alt="pixel" />
            <img src="https://cdn.example.com/banner.png" alt="安全盾牌徽章" />
            <ul>
              <li>设备：Windows 11</li>
              <li>地点：上海</li>
            </ul>
            <blockquote>如非本人操作请立即修改密码</blockquote>
            <a href="https://account.example.com/security">查看安全设置</a>
            <a href="javascript:alert(1)">恶意链接</a>
          </body>
        </html>
    "#;

    let res = sanitize_html_to_paragraphs(html);
    let joined = res.paragraphs.join("\n");

    assert!(joined.contains("安全登录通知"));
    assert!(joined.contains("您的验证码为 739204 & 5分钟内有效。"));
    assert!(joined.contains("安全盾牌徽章"));
    assert!(joined.contains("• 设备：Windows 11"));
    assert!(joined.contains("• 地点：上海"));
    assert!(joined.contains("> 如非本人操作请立即修改密码"));

    // Remote tracking image URLs and script/style contents must be completely absent.
    assert!(!joined.contains("tracker.evil.example"));
    assert!(!joined.contains("open.gif"));
    assert!(!joined.contains("banner.png"));
    assert!(!joined.contains("alert("));
    assert!(!joined.contains("display: none"));

    assert_eq!(
        res.links,
        vec![(
            "查看安全设置".to_owned(),
            "https://account.example.com/security".to_owned()
        )]
    );
}

#[test]
fn ics_invite_parsing_and_calendar_event_conversion() {
    let ics = concat!(
        "BEGIN:VCALENDAR\r\n",
        "VERSION:2.0\r\n",
        "BEGIN:VEVENT\r\n",
        "UID:meeting-2026-q2@example.com\r\n",
        "SUMMARY:NanoIsland v2 架构评审\\, 第\r\n",
        " 二轮\r\n",
        "DTSTART:20260420T090000Z\r\n",
        "DTEND:20260420T100000Z\r\n",
        "LOCATION:A302 会议室\r\n",
        "DESCRIPTION:线上入会链接：https://meeting.example.com/j/889900\r\n",
        "END:VEVENT\r\n",
        "BEGIN:VEVENT\r\n",
        "UID:holiday-20260501@example.com\r\n",
        "SUMMARY:劳动节假期\r\n",
        "DTSTART;VALUE=DATE:20260501\r\n",
        "END:VEVENT\r\n",
        "END:VCALENDAR\r\n",
    );

    let invites = parse_ics_invites(ics);
    assert_eq!(invites.len(), 2);

    let first = &invites[0];
    assert_eq!(first.uid, "meeting-2026-q2@example.com");
    assert_eq!(first.summary, "NanoIsland v2 架构评审, 第二轮");
    assert_eq!(first.location, "A302 会议室");
    assert!(!first.all_day);
    assert_eq!(first.end_unix_secs - first.start_unix_secs, 3_600);
    assert_eq!(
        first.meeting_url.as_deref(),
        Some("https://meeting.example.com/j/889900")
    );

    let ev = first.to_calendar_event("qq1:42", "QQ 邮箱", false);
    assert_eq!(ev.source, CalendarProviderKind::MailInvite);
    assert_eq!(ev.dedup_key, "ics:meeting-2026-q2@example.com");
    assert!(!ev.ignored);

    let second = &invites[1];
    assert!(second.all_day);
    assert_eq!(second.end_unix_secs - second.start_unix_secs, 86_400);
}

#[test]
fn multipart_rfc822_parses_html_and_ics_attachment() {
    let b64_subj = base64::engine::general_purpose::STANDARD.encode("项目周会邀请");
    let raw = format!(
        "From: \"=?UTF-8?B?{}?=\" <pm@example.com>\r\n\
Subject: =?UTF-8?B?{b64_subj}?=\r\n\
Date: Mon, 20 Apr 2026 09:00:00 +0800\r\n\
Content-Type: multipart/mixed; boundary=\"BOUND123\"\r\n\
\r\n\
--BOUND123\r\n\
Content-Type: text/html; charset=UTF-8\r\n\
\r\n\
<p>请准时参加周会，会议验证码 558812</p><img src=\"https://track.example.com/p.gif\" alt=\"\" />\r\n\
--BOUND123\r\n\
Content-Type: text/calendar; method=REQUEST; charset=UTF-8\r\n\
\r\n\
BEGIN:VCALENDAR\r\n\
BEGIN:VEVENT\r\n\
UID:weekly-sync-1\r\n\
SUMMARY:项目周会\r\n\
DTSTART:20260421T020000Z\r\n\
DTEND:20260421T030000Z\r\n\
LOCATION:会议室 B\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n\
--BOUND123--\r\n",
        base64::engine::general_purpose::STANDARD.encode("产品经理")
    );

    let parsed = parse_rfc822_message(raw.as_bytes());
    assert_eq!(parsed.sender, "产品经理");
    assert_eq!(parsed.subject, "项目周会邀请");
    assert_eq!(parsed.otp_code.as_deref(), Some("558812"));
    assert_eq!(parsed.invites.len(), 1);
    assert_eq!(parsed.invites[0].summary, "项目周会");
    assert!(!parsed.paragraphs.join(" ").contains("track.example.com"));
}

#[test]
fn outlook_and_m365_detection_returns_clear_oauth_error() {
    assert!(detect_unsupported_outlook("outlook.office365.com", "user@company.com").is_some());
    assert!(detect_unsupported_outlook("imap-mail.outlook.com", "a@b.com").is_some());
    assert!(detect_unsupported_outlook("imap.custom.com", "alice@outlook.com").is_some());
    assert!(detect_unsupported_outlook("imap.custom.com", "bob@hotmail.com").is_some());
    assert!(detect_unsupported_outlook("imap.custom.com", "carol@live.cn").is_some());

    assert!(detect_unsupported_outlook("imap.qq.com", "123@qq.com").is_none());
    assert!(detect_unsupported_outlook("imap.gmail.com", "dev@gmail.com").is_none());
    assert!(detect_unsupported_outlook("imap.163.com", "dev@163.com").is_none());

    let outlook_acc = MailAccountConfig {
        account_id: "m365-1".to_owned(),
        label: "Work".to_owned(),
        provider: MailProviderKind::CustomImap,
        email: "dev@outlook.com".to_owned(),
        imap_host: "outlook.office365.com".to_owned(),
        imap_port: 993,
        username: "dev@outlook.com".to_owned(),
        use_windows_proxy: false,
        enabled: true,
    };
    let svc = MailService::with_vault(Arc::new(MemoryVault::new()));
    svc.set_accounts(vec![outlook_acc]);
    let status = svc.sync_all_now();
    assert!(status.contains("OAuth2"));
}

#[test]
fn imap_mock_session_login_select_fetch_move_and_idle() {
    let raw_mail = "From: GitHub <noreply@github.com>\r\nSubject: Code\r\n\r\nYour login code is 246810\r\n";
    let script = format!(
        "* OK Mock IMAPS ready\r\n\
A0001 OK LOGIN completed\r\n\
* 1 EXISTS\r\n\
* 1 RECENT\r\n\
* OK [UIDVALIDITY 42] UIDs valid\r\n\
A0002 OK [READ-WRITE] SELECT completed\r\n\
* 1 FETCH (UID 101 FLAGS () BODY[] {{{}}}\r\n\
{raw_mail})\r\n\
A0003 OK FETCH completed\r\n\
A0004 OK STORE completed\r\n\
A0005 BAD MOVE command not supported\r\n\
+ idling\r\n\
* 2 EXISTS\r\n\
A0006 OK IDLE terminated\r\n",
        raw_mail.len()
    );

    let mut session = ImapSession::from_stream(MockImapStream::new(&script)).expect("greeting");
    session.login("alice", "secret").expect("login");
    let status = session.select_inbox().expect("select inbox");
    assert_eq!(status.exists, 1);
    assert_eq!(status.uid_validity, Some(42));

    let msgs = session
        .fetch_recent_messages(status.exists, 20)
        .expect("fetch recent");
    assert_eq!(msgs.len(), 1);
    assert_eq!(msgs[0].uid, 101);
    assert!(!msgs[0].seen);

    session.set_seen(101, true).expect("set seen");
    let move_err = session
        .move_to_trash(101, default_trash_mailbox(MailProviderKind::Qq))
        .expect_err("move unsupported");
    assert!(matches!(move_err, ImapError::MoveUnsupported(_)));

    let idle = session.idle_once_on_stream().expect("idle wakeup");
    assert_eq!(idle, IdleEvent::NewMail { exists: 2 });

    // Verify `SELECT INBOX` and `DONE` were sent on the wire and Junk/Spam was never requested.
    let wire = session.into_inner().sent_text();
    assert!(wire.contains("SELECT INBOX\r\n"));
    assert!(wire.contains("BODY.PEEK[]"));
    assert!(wire.contains("DONE\r\n"));
    assert!(!wire.to_ascii_lowercase().contains("junk"));
    assert!(!wire.to_ascii_lowercase().contains("spam"));

    let proxy = ProxyConfig::parse("http://user:pass@127.0.0.1:7890").expect("parse proxy");
    assert_eq!(proxy.host, "127.0.0.1");
    assert_eq!(proxy.port, 7890);
    assert_eq!(proxy.username.as_deref(), Some("user"));
    let acc = MailAccountConfig {
        provider: MailProviderKind::Gmail,
        imap_host: String::new(),
        imap_port: 0,
        ..Default::default()
    };
    assert_eq!(resolve_host_port(&acc), ("imap.gmail.com".to_owned(), 993));
}

#[test]
fn service_trash_restore_mark_all_read_alerts_and_cache_limit() {
    let vault = Arc::new(MemoryVault::new());
    let svc = MailService::with_vault(vault);
    assert_eq!(svc.module_id(), IslandModuleId::Mail);
    assert!(!svc.snapshot().sync_actions_to_server);

    // Enable otp_only_notify first: ordinary mail produces no alert, OTP mail produces high-priority alert.
    svc.set_otp_only_notify(true);
    let plain_mail = b"From: Team <team@example.com>\r\nSubject: Weekly Notes\r\nDate: Mon, 20 Apr 2026 08:00:00 +0000\r\n\r\nHello team!\r\n";
    svc.ingest_raw_message("qq1", "QQ 邮箱", 1, true, plain_mail);
    assert!(svc.take_alerts().is_empty());

    let otp_mail = b"From: GitHub <noreply@github.com>\r\nSubject: Sign-in verification\r\nDate: Mon, 20 Apr 2026 09:00:00 +0000\r\n\r\nYour verification code is 918273\r\n";
    svc.ingest_raw_message("qq1", "QQ 邮箱", 2, true, otp_mail);
    let alerts = svc.take_alerts();
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].kind, IslandAlertKind::OtpVerification);
    assert!(alerts[0].kind.pierces_avoidance());
    assert_eq!(alerts[0].action_payload.as_deref(), Some("copy_otp:918273"));

    // Trash & restore locally without server sync.
    assert!(svc.handle_action(&IslandAction::Mail(MailAction::MoveToTrash(
        "qq1:1".to_owned()
    ))));
    assert_eq!(svc.snapshot().messages.len(), 1);

    assert!(svc.handle_action(&IslandAction::Mail(MailAction::SetFilter(
        MailFilterMode::Trash
    ))));
    assert_eq!(svc.snapshot().messages.len(), 1);
    assert_eq!(svc.snapshot().messages[0].mail_id, "qq1:1");

    assert!(svc.handle_action(&IslandAction::Mail(MailAction::RestoreFromTrash(
        "qq1:1".to_owned()
    ))));
    assert!(svc.handle_action(&IslandAction::Mail(MailAction::SetFilter(
        MailFilterMode::All
    ))));
    assert_eq!(svc.snapshot().messages.len(), 2);
    assert_eq!(svc.snapshot().unread_count, 2);

    // Mark all read clears unread count across all non-trash messages.
    assert!(svc.handle_action(&IslandAction::Mail(MailAction::MarkAllRead)));
    assert_eq!(svc.snapshot().unread_count, 0);

    // Verify RevealOtp action unmasks expired OTP card.
    assert!(svc.tick_otp_countdown(60));
    assert!(svc.snapshot().active_otp.expect("otp").masked);
    assert!(svc.handle_action(&IslandAction::Mail(MailAction::RevealOtp(
        "qq1:2".to_owned()
    ))));
    assert!(!svc.snapshot().active_otp.expect("otp unmasked").masked);

    // Verify cache cap never exceeds MAX_CACHED_MESSAGES (60).
    for uid in 10..85u32 {
        let msg = format!(
            "From: Bot <bot@example.com>\r\nSubject: Msg {uid}\r\nDate: Mon, 20 Apr 2026 10:00:00 +0000\r\n\r\nBody {uid}\r\n"
        );
        svc.ingest_raw_message("qq1", "QQ 邮箱", uid, true, msg.as_bytes());
    }
    assert_eq!(svc.snapshot().messages.len(), MAX_CACHED_MESSAGES);
}

#[test]
fn alert_action_payloads_and_open_mail_trigger_action() {
    let svc = MailService::with_vault(Arc::new(MemoryVault::new()));
    svc.set_otp_only_notify(false);

    let regular_mail = b"From: Alice <alice@example.com>\r\nSubject: Sprint Review\r\nDate: Mon, 20 Apr 2026 08:30:00 +0000\r\n\r\nPlease review the roadmap.\r\n";
    svc.ingest_raw_message("acc1", "工作邮箱", 11, true, regular_mail);

    let otp_mail = b"From: GitHub <noreply@github.com>\r\nSubject: Sign-in code\r\nDate: Mon, 20 Apr 2026 09:00:00 +0000\r\n\r\nYour verification code is 654321\r\n";
    svc.ingest_raw_message("acc1", "工作邮箱", 12, true, otp_mail);

    let alerts = svc.take_alerts();
    assert_eq!(alerts.len(), 2);
    // Highest priority first: OTP then regular mail.
    assert_eq!(alerts[0].kind, IslandAlertKind::OtpVerification);
    assert_eq!(alerts[0].action_payload.as_deref(), Some("copy_otp:654321"));
    assert_eq!(alerts[1].kind, IslandAlertKind::Info);
    assert_eq!(alerts[1].action_payload.as_deref(), Some("open_mail:acc1:11"));

    // TriggerAlertAction with "open_mail:<id>" opens that message and marks it read.
    assert!(svc.snapshot().selected_detail.is_none());
    assert_eq!(svc.snapshot().unread_count, 2);
    assert!(svc.handle_action(&IslandAction::TriggerAlertAction {
        alert_id: alerts[1].id.clone(),
        payload: "open_mail:acc1:11".to_owned(),
    }));
    let snap = svc.snapshot();
    assert_eq!(
        snap.selected_detail.as_ref().map(|d| d.mail_id.as_str()),
        Some("acc1:11")
    );
    assert_eq!(snap.unread_count, 1);

    // Non-mail or empty alert payloads are ignored.
    assert!(!svc.handle_action(&IslandAction::TriggerAlertAction {
        alert_id: "otp:acc1:12".to_owned(),
        payload: "copy_otp:654321".to_owned(),
    }));
    assert!(!svc.handle_action(&IslandAction::TriggerAlertAction {
        alert_id: "bad".to_owned(),
        payload: "open_mail:   ".to_owned(),
    }));
}

#[test]
fn mail_accounts_persistence_roundtrip_and_default_path() {
    let default_path = default_accounts_storage_path();
    assert_eq!(
        default_path.file_name().and_then(|n| n.to_str()),
        Some(DEFAULT_ACCOUNTS_FILE_NAME)
    );
    assert_eq!(
        default_path
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str()),
        Some("rune-mac-shell")
    );

    let tmp_path = std::env::temp_dir().join(format!(
        "nanoisland_mail_accounts_test_{}.json",
        std::process::id()
    ));
    let _ = fs::remove_file(&tmp_path);

    let accounts = vec![
        MailAccountConfig {
            account_id: "qq-main".to_owned(),
            label: "QQ \"主力\" 邮箱".to_owned(),
            provider: MailProviderKind::Qq,
            email: "123456@qq.com".to_owned(),
            imap_host: "imap.qq.com".to_owned(),
            imap_port: 993,
            username: "123456@qq.com".to_owned(),
            use_windows_proxy: false,
            enabled: true,
        },
        MailAccountConfig {
            account_id: "gmail-work".to_owned(),
            label: "Gmail\\Work".to_owned(),
            provider: MailProviderKind::Gmail,
            email: "dev@gmail.com".to_owned(),
            imap_host: "imap.gmail.com".to_owned(),
            imap_port: 993,
            username: "dev@gmail.com".to_owned(),
            use_windows_proxy: true,
            enabled: false,
        },
        MailAccountConfig {
            account_id: "icloud-1".to_owned(),
            label: "iCloud".to_owned(),
            provider: MailProviderKind::ICloud,
            email: "me@icloud.com".to_owned(),
            imap_host: "imap.mail.me.com".to_owned(),
            imap_port: 993,
            username: "me@icloud.com".to_owned(),
            use_windows_proxy: false,
            enabled: true,
        },
    ];

    let vault = Arc::new(MemoryVault::new());
    let svc = MailService::with_vault_and_storage(vault, Some(tmp_path.clone()));
    svc.set_account_secret("qq-main", "123456@qq.com", "super-secret-imap-auth-code")
        .expect("store secret in vault");
    svc.set_accounts(accounts.clone());

    let raw_json = fs::read_to_string(&tmp_path).expect("persisted mail accounts json");
    assert!(!raw_json.contains("super-secret-imap-auth-code"));
    assert!(raw_json.contains("qq-main"));
    assert!(raw_json.contains("gmail-work"));

    // Reload via production `new_with_storage` constructor.
    let reloaded = MailService::new_with_storage(tmp_path.clone());
    assert_eq!(reloaded.accounts(), accounts);

    // Clearing accounts persists an empty list cleanly.
    reloaded.set_accounts(Vec::new());
    let reloaded_empty = MailService::new_with_storage(tmp_path.clone());
    assert!(reloaded_empty.accounts().is_empty());

    let _ = fs::remove_file(&tmp_path);
}

#[test]
fn imap_proxy_target_host_rejects_crlf_and_oversized_line_is_bounded() {
    assert!(crate::imap_transport::validate_proxy_target_host("imap.qq.com").is_ok());
    assert!(
        crate::imap_transport::validate_proxy_target_host("imap.qq.com\r\nX-Injected: 1").is_err(),
        "CRLF injection in CONNECT target_host must be rejected"
    );
    assert!(
        crate::imap_transport::validate_proxy_target_host("imap.qq.com evil").is_err(),
        "whitespace in CONNECT target_host must be rejected"
    );

    struct HugeLineStream {
        remaining: usize,
    }
    impl std::io::Read for HugeLineStream {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.remaining == 0 {
                return Ok(0);
            }
            let n = buf.len().min(self.remaining);
            buf[..n].fill(b'A');
            self.remaining -= n;
            Ok(n)
        }
    }
    impl std::io::Write for HugeLineStream {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let res = crate::imap_client::ImapSession::from_stream(HugeLineStream {
        remaining: 2 * 1024 * 1024,
    });
    assert!(
        res.is_err(),
        "unterminated >1 MiB IMAP line must fail safely without unbounded memory growth"
    );
}
