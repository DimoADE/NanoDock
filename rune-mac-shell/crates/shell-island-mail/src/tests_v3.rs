//! Stage 1-C v3 unit tests covering Windows proxy parsing, OTP toggle, Outlook handling,
//! segmented IMAP fetch, NetEase 163/126 ID handshake, `on_change`, and account CRUD APIs.

use std::collections::HashSet;
use std::fs;
use std::io::{Cursor, Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use base64::Engine as _;
use shell_island_core::{
    IslandAction, IslandAlertKind, IslandServiceProvider, MailAccountConfig, MailAction,
    MailProviderKind,
};

use crate::imap_client::{
    ImapSession, MAX_SINGLE_MESSAGE_BODY_BYTES, ProxyConfig, default_trash_mailbox,
    detect_unsupported_outlook_account, needs_pre_login_id,
};
use crate::parser::parse_rfc822_message;
use crate::service::MailService;
use crate::sync::{authenticate_and_select_inbox, fetch_uncached_messages};
use crate::vault::{MemoryVault, SecretVault};

struct MockWire {
    incoming: Cursor<Vec<u8>>,
    outgoing: Vec<u8>,
}

impl MockWire {
    fn new(script: &str) -> Self {
        Self {
            incoming: Cursor::new(script.as_bytes().to_vec()),
            outgoing: Vec::new(),
        }
    }

    fn sent(&self) -> String {
        String::from_utf8_lossy(&self.outgoing).into_owned()
    }
}

impl Read for MockWire {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.incoming.read(buf)
    }
}

impl Write for MockWire {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.outgoing.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn windows_proxy_server_string_parsing_handles_single_and_multi_protocol() {
    let single = ProxyConfig::parse_windows_proxy_server("127.0.0.1:7890").expect("single proxy");
    assert_eq!(single.host, "127.0.0.1");
    assert_eq!(single.port, 7890);
    assert_eq!(single.username, None);

    let ipv6 = ProxyConfig::parse_windows_proxy_server("[::1]:7890").expect("ipv6 proxy");
    assert_eq!(ipv6.host, "::1");
    assert_eq!(ipv6.port, 7890);

    // Multi-protocol list prefers `https=` over `http=`.
    let multi = ProxyConfig::parse_windows_proxy_server(
        "http=127.0.0.1:7890;https=127.0.0.1:7891;ftp=127.0.0.1:7892;socks=127.0.0.1:7893",
    )
    .expect("multi proxy");
    assert_eq!(multi.host, "127.0.0.1");
    assert_eq!(multi.port, 7891);

    // Falls back to `http=` when `https=` is absent.
    let http_only = ProxyConfig::parse_windows_proxy_server(
        "HTTP=http://127.0.0.1:8080;socks=127.0.0.1:1080",
    )
    .expect("http fallback");
    assert_eq!(http_only.host, "127.0.0.1");
    assert_eq!(http_only.port, 8080);

    // Pure socks or unsupported schemes/paths are rejected cleanly.
    assert!(ProxyConfig::parse_windows_proxy_server("socks=127.0.0.1:1080").is_none());
    assert!(ProxyConfig::parse_windows_proxy_server("socks5://127.0.0.1:1080").is_none());
    assert!(ProxyConfig::parse_windows_proxy_server("http://127.0.0.1:8080/bad").is_none());
    assert!(ProxyConfig::parse_windows_proxy_server("127.0.0.1:0").is_none());
    assert!(ProxyConfig::parse_windows_proxy_server("   ").is_none());
}

#[test]
fn otp_enabled_toggle_gates_active_otp_and_alerts() {
    let svc = MailService::with_vault(Arc::new(MemoryVault::new()));
    assert!(svc.snapshot().otp_enabled);

    let otp_mail_1 = b"From: GitHub <noreply@github.com>\r\nSubject: Login code\r\nDate: Mon, 20 Apr 2026 09:00:00 +0000\r\n\r\nYour verification code is 123456\r\n";
    svc.ingest_raw_message("acc1", "QQ 邮箱", 1, true, otp_mail_1);
    assert_eq!(
        svc.snapshot().active_otp.as_ref().map(|c| c.code.as_str()),
        Some("123456")
    );

    // Turning off OTP immediately clears active_otp and purges queued OTP alerts.
    svc.set_otp_enabled(false);
    let snap = svc.snapshot();
    assert!(!snap.otp_enabled);
    assert!(snap.active_otp.is_none());
    assert!(
        svc.take_alerts()
            .into_iter()
            .all(|a| a.kind != IslandAlertKind::OtpVerification)
    );

    // Ingesting another OTP email while disabled must not generate active_otp or OTP alert.
    svc.set_otp_only_notify(true);
    let otp_mail_2 = b"From: Google <no-reply@accounts.google.com>\r\nSubject: Security code\r\nDate: Mon, 20 Apr 2026 09:05:00 +0000\r\n\r\nYour verification code is 654321\r\n";
    let summary = svc
        .ingest_raw_message("acc1", "QQ 邮箱", 2, true, otp_mail_2)
        .expect("message ingested");
    assert!(summary.otp_code.is_none());
    assert!(svc.snapshot().active_otp.is_none());
    assert!(svc.take_alerts().is_empty());

    // Re-enabling OTP resumes extraction for new messages.
    svc.set_otp_enabled(true);
    let otp_mail_3 = b"From: Apple <appleid@id.apple.com>\r\nSubject: Verify\r\nDate: Mon, 20 Apr 2026 09:10:00 +0000\r\n\r\nYour verification code is 778899\r\n";
    svc.ingest_raw_message("acc1", "QQ 邮箱", 3, true, otp_mail_3);
    assert_eq!(
        svc.snapshot().active_otp.as_ref().map(|c| c.code.as_str()),
        Some("778899")
    );
    let alerts = svc.take_alerts();
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].kind, IslandAlertKind::OtpVerification);
}

#[test]
fn outlook_provider_shows_clear_chinese_hint_persists_and_does_not_spin() {
    let tmp_path = std::env::temp_dir().join(format!(
        "nanoisland_mail_outlook_test_{}.json",
        std::process::id()
    ));
    let _ = fs::remove_file(&tmp_path);

    let vault = Arc::new(MemoryVault::new());
    let svc = MailService::with_vault_and_storage(vault, Some(tmp_path.clone()));
    let changes = Arc::new(AtomicUsize::new(0));
    let changes_cb = Arc::clone(&changes);
    svc.set_on_change(Arc::new(move || {
        changes_cb.fetch_add(1, Ordering::SeqCst);
    }));

    let outlook = MailAccountConfig {
        account_id: "outlook-work".to_owned(),
        label: String::new(),
        provider: MailProviderKind::Outlook,
        email: "alice@contoso.com".to_owned(),
        imap_host: String::new(),
        imap_port: 0,
        username: String::new(),
        use_windows_proxy: false,
        enabled: true,
    };
    assert!(detect_unsupported_outlook_account(&outlook).is_some());
    assert_eq!(default_trash_mailbox(MailProviderKind::Outlook), "Deleted");

    svc.upsert_account(outlook, None).expect("upsert outlook");
    let summaries = svc.account_summaries();
    assert_eq!(summaries.len(), 1);
    assert!(!summaries[0].healthy);
    assert!(summaries[0].status_text.contains("OAuth2"));
    assert!(summaries[0].status_text.contains("禁用"));
    assert_eq!(summaries[0].imap_host, "outlook.office365.com");
    assert_eq!(summaries[0].imap_port, 993);

    svc.sync_account_now("outlook-work");
    let snap = svc.snapshot();
    assert!(snap.last_sync_status.contains("OAuth2"));
    assert_eq!(snap.connected_accounts, 0);

    // Background worker must not spin/retry an already oauth_blocked Outlook account.
    let before_start = changes.load(Ordering::SeqCst);
    svc.start();
    std::thread::sleep(Duration::from_millis(160));
    svc.stop();
    assert_eq!(changes.load(Ordering::SeqCst), before_start);

    // Persisted JSON round-trips `MailProviderKind::Outlook`.
    let reloaded = MailService::new_with_storage(tmp_path.clone());
    assert_eq!(reloaded.accounts().len(), 1);
    assert_eq!(reloaded.accounts()[0].provider, MailProviderKind::Outlook);

    let _ = fs::remove_file(&tmp_path);
}

#[test]
fn account_crud_vault_isolation_and_on_change_callbacks() {
    let tmp_path = std::env::temp_dir().join(format!(
        "nanoisland_mail_crud_test_{}.json",
        std::process::id()
    ));
    let _ = fs::remove_file(&tmp_path);

    let vault = Arc::new(MemoryVault::new());
    let svc = MailService::with_vault_and_storage(Arc::clone(&vault) as Arc<dyn SecretVault>, Some(tmp_path.clone()));
    let hit_count = Arc::new(AtomicUsize::new(0));
    let hit_cb = Arc::clone(&hit_count);
    svc.set_on_change(Arc::new(move || {
        hit_cb.fetch_add(1, Ordering::SeqCst);
    }));

    // Validation errors.
    assert!(
        svc.upsert_account(MailAccountConfig::default(), None)
            .is_err()
    );
    assert!(
        svc.upsert_account(
            MailAccountConfig {
                provider: MailProviderKind::CustomImap,
                email: "me@corp.example".to_owned(),
                imap_host: String::new(),
                ..Default::default()
            },
            None
        )
        .is_err()
    );
    assert!(svc.delete_account("   ").is_err());

    // Create Gmail account with secret stored strictly in vault.
    let gmail = MailAccountConfig {
        account_id: "gmail-1".to_owned(),
        label: String::new(),
        provider: MailProviderKind::Gmail,
        email: "dev@gmail.com".to_owned(),
        imap_host: String::new(),
        imap_port: 0,
        username: String::new(),
        use_windows_proxy: true,
        enabled: true,
    };
    svc.upsert_account(gmail.clone(), Some("app-secret-1234"))
        .expect("upsert gmail");
    assert_eq!(
        vault.read_secret("gmail-1").expect("vault read").as_deref(),
        Some("app-secret-1234")
    );
    let raw_json = fs::read_to_string(&tmp_path).expect("json file");
    assert!(!raw_json.contains("app-secret-1234"));

    let summaries = svc.account_summaries();
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].label, "Gmail");
    assert_eq!(summaries[0].imap_host, "imap.gmail.com");
    assert_eq!(summaries[0].imap_port, 993);
    assert!(summaries[0].use_windows_proxy);

    // Update label without passing a new secret keeps existing vault secret intact.
    let mut updated = gmail;
    updated.label = "工作 Gmail".to_owned();
    svc.upsert_account(updated, None).expect("update gmail");
    assert_eq!(svc.account_summaries()[0].label, "工作 Gmail");
    assert_eq!(
        vault.read_secret("gmail-1").expect("vault read").as_deref(),
        Some("app-secret-1234")
    );

    // Ingest message for this account and verify delete_account cleans up messages + OTP + vault.
    let otp_mail = b"From: GitHub <noreply@github.com>\r\nSubject: Code\r\nDate: Mon, 20 Apr 2026 09:00:00 +0000\r\n\r\nYour verification code is 445566\r\n";
    svc.ingest_raw_message("gmail-1", "工作 Gmail", 7, true, otp_mail);
    assert_eq!(svc.snapshot().messages.len(), 1);
    assert!(svc.snapshot().active_otp.is_some());

    let before_toggle = hit_count.load(Ordering::SeqCst);
    assert!(svc.handle_action(&IslandAction::Mail(MailAction::ToggleRead(
        "gmail-1:7".to_owned()
    ))));
    assert!(hit_count.load(Ordering::SeqCst) > before_toggle);

    svc.delete_account("gmail-1").expect("delete gmail");
    assert!(svc.account_summaries().is_empty());
    assert!(svc.snapshot().messages.is_empty());
    assert!(svc.snapshot().active_otp.is_none());
    assert_eq!(vault.read_secret("gmail-1").expect("vault deleted"), None);

    let _ = fs::remove_file(&tmp_path);
}

#[test]
fn imap_skips_cached_uids_and_uses_segmented_fetch_skipping_large_attachments() {
    let header = "From: GitHub <noreply@github.com>\r\nSubject: Login code\r\nContent-Type: multipart/mixed; boundary=\"orig\"\r\n\r\n";
    let plain_mime = "Content-Type: text/plain; charset=UTF-8\r\n\r\n";
    let plain_body = "Your verification code is 834921.";
    let ics_mime = "Content-Type: text/calendar; charset=UTF-8\r\nContent-Transfer-Encoding: base64\r\n\r\n";
    let ics_b64 = base64::engine::general_purpose::STANDARD.encode(
        "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:seg-meeting-1\r\nSUMMARY:项目评审\r\nDTSTART:20260421T020000Z\r\nDTEND:20260421T030000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
    );
    let structure = r#"((("TEXT" "PLAIN" ("CHARSET" "UTF-8") NIL NIL "7BIT" 100 1) "ALTERNATIVE")("APPLICATION" "ZIP" ("NAME" "huge.zip") NIL NIL "BASE64" 33554432)("TEXT" "CALENDAR" ("CHARSET" "UTF-8") NIL NIL "BASE64" 200 4) "MIXED")"#;

    let script = format!(
        "* OK Mock IMAP\r\n\
* 1 FETCH (UID 101 FLAGS (\\Seen) RFC822.SIZE 1024)\r\n\
* 2 FETCH (UID 102 FLAGS () RFC822.SIZE 33560000)\r\n\
A0001 OK FETCH completed\r\n\
* 2 FETCH (UID 102 FLAGS () BODYSTRUCTURE {structure} BODY[HEADER] {{{}}}\r\n\
{header})\r\n\
A0002 OK FETCH completed\r\n\
* 2 FETCH (UID 102 BODY[1.1.MIME] {{{}}}\r\n\
{plain_mime} BODY[1.1] {{{}}}\r\n\
{plain_body})\r\n\
A0003 OK FETCH completed\r\n\
* 2 FETCH (UID 102 BODY[3.MIME] {{{}}}\r\n\
{ics_mime} BODY[3] {{{}}}\r\n\
{ics_b64})\r\n\
A0004 OK FETCH completed\r\n",
        header.len(),
        plain_mime.len(),
        plain_body.len(),
        ics_mime.len(),
        ics_b64.len()
    );

    let mut session = ImapSession::from_stream(MockWire::new(&script)).expect("greeting");
    let mut cached = HashSet::new();
    cached.insert(101);

    let fetched = fetch_uncached_messages(&mut session, 2, 20, &cached).expect("uncached fetch");
    assert_eq!(fetched.len(), 1);
    assert_eq!(fetched[0].uid, 102);

    let parsed = parse_rfc822_message(&fetched[0].raw_rfc822);
    assert_eq!(parsed.otp_code.as_deref(), Some("834921"));
    assert_eq!(parsed.invites.len(), 1);
    assert_eq!(parsed.invites[0].summary, "项目评审");

    let wire = session.into_inner().sent();
    assert!(!wire.contains("UID FETCH 101"), "cached UID must be skipped");
    assert!(
        !wire.contains("BODY.PEEK[2]"),
        "32MB zip attachment part 2 must never be requested"
    );
    assert!(!wire.contains("BODY.PEEK[]"));
}

#[test]
fn imap_bodystructure_rejection_falls_back_to_size_bounded_text_fetch() {
    let header = "From: Ops <ops@example.com>\r\nSubject: Alert\r\nContent-Type: text/plain; charset=UTF-8\r\n\r\n";
    let body = "Your security code is 990011.";
    let script = format!(
        "* OK Legacy IMAP\r\n\
A0001 BAD BODYSTRUCTURE unsupported\r\n\
* 1 FETCH (UID 55 FLAGS () BODY[HEADER] {{{}}}\r\n\
{header} BODY[TEXT]<0> {{{}}}\r\n\
{body})\r\n\
A0002 OK FETCH completed\r\n",
        header.len(),
        body.len()
    );

    let mut session = ImapSession::from_stream(MockWire::new(&script)).expect("greeting");
    let msg = session
        .fetch_message_lightweight(55, Some(500_000), false)
        .expect("fallback fetch")
        .expect("message");
    let parsed = parse_rfc822_message(&msg.raw_rfc822);
    assert_eq!(parsed.otp_code.as_deref(), Some("990011"));

    let wire = session.into_inner().sent();
    assert!(wire.contains(&format!(
        "BODY.PEEK[TEXT]<0.{MAX_SINGLE_MESSAGE_BODY_BYTES}>"
    )));
}

#[test]
fn netease_163_126_rfc2971_id_handshake_handles_pre_login_and_unsafe_login_retry() {
    assert!(needs_pre_login_id(MailProviderKind::NetEase163));
    assert!(needs_pre_login_id(MailProviderKind::NetEase126));
    assert!(!needs_pre_login_id(MailProviderKind::Qq));

    let script = "\
* OK Coremail System IMap Server Ready\r\n\
A0001 BAD ID before login not allowed\r\n\
A0002 OK LOGIN completed\r\n\
* ID (\"name\" \"Coremail\")\r\n\
A0003 OK ID completed\r\n\
A0004 NO SELECT Unsafe Login. Please contact kefu@188.com\r\n\
* ID (\"name\" \"Coremail\")\r\n\
A0005 OK ID completed\r\n\
* 3 EXISTS\r\n\
A0006 OK [READ-WRITE] SELECT completed\r\n";

    let mut session = ImapSession::from_stream(MockWire::new(script)).expect("greeting");
    let acc = MailAccountConfig {
        account_id: "163-1".to_owned(),
        label: "163 邮箱".to_owned(),
        provider: MailProviderKind::NetEase163,
        email: "user@163.com".to_owned(),
        imap_host: "imap.163.com".to_owned(),
        imap_port: 993,
        username: "user@163.com".to_owned(),
        use_windows_proxy: false,
        enabled: true,
    };

    let inbox = authenticate_and_select_inbox(&mut session, &acc, "auth-code").expect("163 auth");
    assert_eq!(inbox.exists, 3);

    let wire = session.into_inner().sent();
    let first_id = wire.find("ID (\"name\"").expect("pre-login ID");
    let login_pos = wire.find("LOGIN ").expect("LOGIN");
    assert!(first_id < login_pos, "163/126 must attempt ID before LOGIN");
}

#[test]
fn daozai_aligned_otp_explicit_lifetime_masking_and_detail_privacy() {
    use crate::otp::{extract_explicit_otp_lifetime_secs, mask_otp_in_text};

    // Explicit lifetime parsing aligns with Daozai's mail_privacy rules.
    assert_eq!(
        extract_explicit_otp_lifetime_secs("验证码 123456 有效期为30秒", "", "123456"),
        Some(30)
    );
    assert_eq!(
        extract_explicit_otp_lifetime_secs(
            "",
            "Your verification code 123456 is valid for 5 minutes.",
            "123456"
        ),
        Some(300)
    );
    assert_eq!(
        extract_explicit_otp_lifetime_secs("验证码 123456，会员有效期30分钟", "", "123456"),
        None
    );
    assert_eq!(
        extract_explicit_otp_lifetime_secs("验证码 123456 有效期999小时", "", "123456"),
        None
    );

    // Masking covers full-width, zero-width, and hyphenated variants.
    assert_eq!(mask_otp_in_text("验证码 １２３４５６", "123456"), "验证码 ••••••");
    assert_eq!(mask_otp_in_text("验证码 12\u{200b}3456", "123456"), "验证码 ••••••");
    assert_eq!(mask_otp_in_text("验证码 123-456", "123456"), "验证码 ••••••");

    // Ingesting an OTP with explicit 30s lifetime clamps countdown to 30s even under 60s policy,
    // and once expired its detail view masks the digits until explicitly revealed.
    let svc = MailService::with_vault(Arc::new(MemoryVault::new()));
    let mail = b"From: Test <noreply@test.com>\r\nSubject: Verify\r\nDate: Mon, 20 Apr 2026 09:00:00 +0000\r\n\r\nYour verification code 884422 is valid for 25 seconds.\r\n";
    svc.ingest_raw_message("acc1", "Mail", 77, true, mail);
    let active = svc.snapshot().active_otp.expect("active otp");
    assert_eq!(active.auto_hide_remaining_secs, 25);

    svc.handle_action(&IslandAction::Mail(MailAction::OpenMessage("acc1:77".into())));
    assert_eq!(
        svc.snapshot().selected_detail.as_ref().and_then(|d| d.otp_code.as_deref()),
        Some("884422")
    );

    // Expire the countdown: detail masks the code and body paragraphs.
    svc.tick_otp_countdown(30);
    let hidden_detail = svc.snapshot().selected_detail.expect("detail");
    assert_eq!(hidden_detail.otp_code.as_deref(), Some("••••••"));
    assert!(hidden_detail.paragraphs.iter().all(|p| !p.contains("884422")));

    // Explicit RevealOtp unmasks it again.
    svc.handle_action(&IslandAction::Mail(MailAction::RevealOtp("acc1:77".into())));
    let revealed_detail = svc.snapshot().selected_detail.expect("revealed detail");
    assert_eq!(revealed_detail.otp_code.as_deref(), Some("884422"));
}
