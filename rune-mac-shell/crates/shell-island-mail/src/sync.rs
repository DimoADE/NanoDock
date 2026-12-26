//! Synchronous IMAPS ingestion and remote action sync helpers used by [`crate::service::MailService`].

use std::collections::HashSet;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use shell_island_core::{
    CalendarEvent, IslandAlertBanner, IslandAlertKind, MailAccountConfig, MailDetail, MailSummary,
    OtpCard,
};

use crate::imap_client::{
    DEFAULT_FETCH_LIMIT, DEFAULT_IMAP_TIMEOUT, ImapClient, ImapError, ImapSession, InboxStatus,
    ProxyConfig, default_trash_mailbox, detect_unsupported_outlook_account, needs_pre_login_id,
};
use crate::otp::extract_explicit_otp_lifetime_secs;
use crate::parser::parse_rfc822_message;
use crate::service::{
    AccountRuntimeStatus, CachedMessage, MAX_CACHED_MESSAGES, MailServiceState,
};
use crate::vault::SecretVault;

pub(crate) fn sync_accounts_once(
    state: &Arc<Mutex<MailServiceState>>,
    vault: &Arc<dyn SecretVault>,
) -> String {
    let (accounts, proxy) = match state.lock() {
        Ok(st) => (st.accounts.clone(), st.proxy.clone()),
        Err(_) => return "邮箱服务状态异常".to_owned(),
    };
    let enabled: Vec<MailAccountConfig> = accounts.into_iter().filter(|a| a.enabled).collect();
    if enabled.is_empty() {
        let msg = "未配置已启用的邮箱账号".to_owned();
        if let Ok(mut st) = state.lock() {
            st.connected_accounts = 0;
            st.healthy = true;
            st.last_sync_status = msg.clone();
        }
        return msg;
    }

    let mut connected = 0u32;
    let mut last_error: Option<String> = None;

    for account in &enabled {
        match sync_single_account(state, vault, account, proxy.as_ref()) {
            Ok(()) => {
                connected += 1;
                record_account_status(state, &account.account_id, "已连接".to_owned(), true, false);
            }
            Err(err) => {
                let msg = err.user_message();
                let oauth_blocked = matches!(err, ImapError::OAuthUnsupported(_));
                record_account_status(
                    state,
                    &account.account_id,
                    msg.clone(),
                    false,
                    oauth_blocked,
                );
                last_error = Some(msg);
            }
        }
    }

    let status_msg = match (connected, last_error) {
        (c, None) => format!("已同步 {c} 个邮箱"),
        (0, Some(err)) => err,
        (c, Some(err)) => format!("已同步 {c} 个邮箱（部分异常：{err}）"),
    };

    if let Ok(mut st) = state.lock() {
        st.connected_accounts = connected;
        st.healthy = connected > 0;
        st.last_sync_status = status_msg.clone();
    }
    status_msg
}

pub(crate) fn sync_single_account_by_id(
    state: &Arc<Mutex<MailServiceState>>,
    vault: &Arc<dyn SecretVault>,
    account_id: &str,
) -> String {
    let (account, proxy) = match state.lock() {
        Ok(st) => (
            st.accounts
                .iter()
                .find(|a| a.account_id == account_id)
                .cloned(),
            st.proxy.clone(),
        ),
        Err(_) => return "邮箱服务状态异常".to_owned(),
    };
    let Some(account) = account else {
        return "未找到指定邮箱账号".to_owned();
    };
    if !account.enabled {
        let msg = "该邮箱账号已停用".to_owned();
        record_account_status(state, &account.account_id, msg.clone(), true, false);
        return msg;
    }

    let status_msg = match sync_single_account(state, vault, &account, proxy.as_ref()) {
        Ok(()) => {
            record_account_status(state, &account.account_id, "已连接".to_owned(), true, false);
            format!("已同步 {}", display_account_label(&account))
        }
        Err(err) => {
            let msg = err.user_message();
            let oauth_blocked = matches!(err, ImapError::OAuthUnsupported(_));
            record_account_status(
                state,
                &account.account_id,
                msg.clone(),
                false,
                oauth_blocked,
            );
            msg
        }
    };

    if let Ok(mut st) = state.lock() {
        let connected = st
            .accounts
            .iter()
            .filter(|a| {
                a.enabled
                    && st
                        .account_statuses
                        .get(&a.account_id)
                        .is_some_and(|s| s.healthy && !s.oauth_blocked)
            })
            .count() as u32;
        st.connected_accounts = connected;
        st.healthy = connected > 0;
        st.last_sync_status = status_msg.clone();
    }
    status_msg
}

/// Runs robust IMAP authentication and `INBOX` selection, ensuring NetEase 163/126 RFC 2971 `ID`
/// handshake succeeds whether the gateway requires `ID` before `LOGIN`, after `LOGIN`, or before
/// `SELECT INBOX`.
pub(crate) fn authenticate_and_select_inbox<S: Read + Write>(
    session: &mut ImapSession<S>,
    account: &MailAccountConfig,
    secret: &str,
) -> Result<InboxStatus, ImapError> {
    let username = effective_username(account);
    let requires_id = needs_pre_login_id(account.provider);
    let pre_id_ok = if requires_id {
        session.send_client_id()
    } else {
        false
    };

    session.login(&username, secret)?;

    if !pre_id_ok {
        let _ = session.send_client_id();
    }

    match session.select_inbox() {
        Ok(status) => Ok(status),
        Err(ImapError::ProtocolError(msg)) if requires_id && is_unsafe_login_hint(&msg) => {
            let _ = session.send_client_id();
            session.select_inbox()
        }
        Err(err) => Err(err),
    }
}

/// Synchronizes a single mailbox over an already-authenticated `ImapSession`, skipping any UIDs
/// already cached in `cached_uids` and fetching only lightweight MIME parts for new messages.
pub(crate) fn fetch_uncached_messages<S: Read + Write>(
    session: &mut ImapSession<S>,
    exists: u32,
    limit: usize,
    cached_uids: &HashSet<u32>,
) -> Result<Vec<crate::imap_client::RawImapMessage>, ImapError> {
    let metas = session.fetch_recent_metadata(exists, limit)?;
    let mut fetched = Vec::new();
    for meta in metas {
        if meta.uid != 0 && cached_uids.contains(&meta.uid) {
            continue;
        }
        if let Some(raw) =
            session.fetch_message_lightweight(meta.uid, meta.rfc822_size, meta.seen)?
        {
            fetched.push(raw);
        }
    }
    Ok(fetched)
}

fn sync_single_account(
    state: &Arc<Mutex<MailServiceState>>,
    vault: &Arc<dyn SecretVault>,
    account: &MailAccountConfig,
    proxy: Option<&ProxyConfig>,
) -> Result<(), ImapError> {
    if let Some(reason) = detect_unsupported_outlook_account(account) {
        return Err(ImapError::OAuthUnsupported(reason));
    }
    let secret = vault
        .read_secret(&account.account_id)
        .map_err(|e| ImapError::AuthFailed(e.to_string()))?
        .ok_or_else(|| ImapError::AuthFailed("未找到邮箱授权码，请重新保存凭据".to_owned()))?;

    let cached_uids: HashSet<u32> = state
        .lock()
        .map(|st| {
            st.messages
                .iter()
                .filter(|m| m.summary.account_id == account.account_id)
                .map(|m| m.summary.uid)
                .collect()
        })
        .unwrap_or_default();

    let mut client = ImapClient::connect(account, proxy, DEFAULT_IMAP_TIMEOUT)?;
    let inbox = authenticate_and_select_inbox(&mut client, account, &secret)?;
    let raw_messages =
        fetch_uncached_messages(&mut client, inbox.exists, DEFAULT_FETCH_LIMIT, &cached_uids)?;
    client.logout();

    if raw_messages.is_empty() {
        return Ok(());
    }
    let label = display_account_label(account);
    // Parse RFC822 MIME / HTML / OTP / ICS payloads outside `state.lock()` so UI reads never
    // stall on heavy MIME decoding, then batch-insert and sort once.
    let pre_parsed: Vec<_> = raw_messages
        .into_iter()
        .map(|raw| (raw.uid, !raw.seen, parse_rfc822_message(&raw.raw_rfc822)))
        .collect();
    if let Ok(mut st) = state.lock() {
        let is_initial_sync = !st.initialized_accounts.contains(&account.account_id);
        st.initialized_accounts.insert(account.account_id.clone());
        let is_new = !is_initial_sync;
        let mut inserted_any = false;
        for (uid, unread, parsed) in pre_parsed {
            if insert_pre_parsed_message(
                &mut st,
                &account.account_id,
                &label,
                uid,
                unread,
                parsed,
                false,
                is_new,
                true,
            )
            .is_some()
            {
                inserted_any = true;
            }
        }
        if inserted_any {
            sort_and_trim_cache(&mut st);
        }
    }

    Ok(())
}

pub(crate) fn insert_parsed_message(
    st: &mut MailServiceState,
    account_id: &str,
    account_label: &str,
    uid: u32,
    unread: bool,
    raw_rfc822: &[u8],
) -> Option<MailSummary> {
    let mail_id = format!("{account_id}:{uid}");
    if st.messages.iter().any(|m| m.summary.mail_id == mail_id) {
        return None;
    }
    let parsed = parse_rfc822_message(raw_rfc822);
    insert_pre_parsed_message(
        st,
        account_id,
        account_label,
        uid,
        unread,
        parsed,
        true,
        true,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
fn insert_pre_parsed_message(
    st: &mut MailServiceState,
    account_id: &str,
    account_label: &str,
    uid: u32,
    unread: bool,
    parsed: crate::parser::ParsedMail,
    sort_now: bool,
    is_new: bool,
    enforce_age: bool,
) -> Option<MailSummary> {
    let mail_id = format!("{account_id}:{uid}");
    if st.messages.iter().any(|m| m.summary.mail_id == mail_id) {
        return None;
    }
    let effective_otp = if st.otp_enabled {
        parsed.otp_code.clone()
    } else {
        None
    };

    let summary = MailSummary {
        mail_id: mail_id.clone(),
        account_id: account_id.to_owned(),
        account_label: account_label.to_owned(),
        uid,
        sender: parsed.sender.clone(),
        subject: parsed.subject.clone(),
        snippet: parsed.snippet.clone(),
        received_unix_secs: parsed.received_unix_secs,
        unread,
        in_trash: false,
        otp_code: effective_otp.clone(),
        has_calendar_invite: !parsed.invites.is_empty(),
        invite_ignored: false,
    };
    let detail = MailDetail {
        mail_id: mail_id.clone(),
        sender: parsed.sender,
        subject: parsed.subject,
        received_text: parsed.received_text,
        paragraphs: parsed.paragraphs,
        links: parsed.links,
        otp_code: effective_otp.clone(),
        has_calendar_invite: !parsed.invites.is_empty(),
    };

    if is_new && let Some(code) = &effective_otp {
        let joined_body = detail.paragraphs.join("\n");
        let explicit = extract_explicit_otp_lifetime_secs(&detail.subject, &joined_body, code);
        let limit = st
            .otp_manager
            .policy()
            .as_secs()
            .min(explicit.unwrap_or(u32::MAX));
        let remaining = if enforce_age && summary.received_unix_secs > 0 {
            let now_unix = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs() as i64);
            if now_unix >= summary.received_unix_secs {
                let age = (now_unix - summary.received_unix_secs).min(u32::MAX as i64) as u32;
                limit.saturating_sub(age)
            } else {
                limit
            }
        } else {
            limit
        };
        if remaining > 0 {
            let card = OtpCard {
                mail_id: mail_id.clone(),
                account_id: account_id.to_owned(),
                code: code.clone(),
                sender: summary.sender.clone(),
                subject: summary.subject.clone(),
                received_unix_secs: summary.received_unix_secs,
                auto_hide_remaining_secs: remaining,
                masked: false,
            };
            st.otp_manager.activate_with_limit(card, remaining);
            st.alerts.push(IslandAlertBanner {
                id: format!("otp:{mail_id}"),
                kind: IslandAlertKind::OtpVerification,
                title: format!("验证码 {code}"),
                body: format!("{} · {}", summary.sender, summary.subject),
                action_label: Some(format!("复制 {code}")),
                action_payload: Some(format!("copy_otp:{code}")),
                ttl_secs: remaining.min(30),
            });
        }
    } else if is_new && !st.otp_only_notify && unread {
        st.alerts.push(IslandAlertBanner {
            id: format!("mail:{mail_id}"),
            kind: IslandAlertKind::Info,
            title: summary.sender.clone(),
            body: summary.subject.clone(),
            action_label: Some("查看邮件".to_owned()),
            action_payload: Some(format!("open_mail:{}", summary.mail_id)),
            ttl_secs: 10,
        });
    }

    for invite in &parsed.invites {
        let event = invite.to_calendar_event(&mail_id, account_label, false);
        push_or_replace_invite(&mut st.extracted_invites, event);
    }

    st.messages.push(CachedMessage {
        summary: summary.clone(),
        detail,
        invites: parsed.invites,
    });
    if sort_now {
        sort_and_trim_cache(st);
    }
    Some(summary)
}

pub(crate) fn sync_remote_seen(
    state: &Arc<Mutex<MailServiceState>>,
    vault: &Arc<dyn SecretVault>,
    account_id: &str,
    uids: &[u32],
    seen: bool,
) {
    let Some((account, proxy, secret)) = resolve_remote_context(state, vault, account_id) else {
        return;
    };
    let res = (|| -> Result<(), ImapError> {
        let mut client = ImapClient::connect(&account, proxy.as_ref(), DEFAULT_IMAP_TIMEOUT)?;
        let _ = authenticate_and_select_inbox(&mut client, &account, &secret)?;
        for &uid in uids {
            client.set_seen(uid, seen)?;
        }
        client.logout();
        Ok(())
    })();
    if let Err(err) = res
        && let Ok(mut st) = state.lock()
    {
        st.last_sync_status = err.user_message();
    }
}

pub(crate) fn sync_remote_trash(
    state: &Arc<Mutex<MailServiceState>>,
    vault: &Arc<dyn SecretVault>,
    account_id: &str,
    uid: u32,
    to_trash: bool,
) {
    let Some((account, proxy, secret)) = resolve_remote_context(state, vault, account_id) else {
        return;
    };
    let trash = default_trash_mailbox(account.provider);
    let res = (|| -> Result<(), ImapError> {
        let mut client = ImapClient::connect(&account, proxy.as_ref(), DEFAULT_IMAP_TIMEOUT)?;
        let _ = authenticate_and_select_inbox(&mut client, &account, &secret)?;
        if to_trash {
            client.move_to_trash(uid, trash)?;
        } else {
            client.restore_from_trash(uid, trash)?;
        }
        client.logout();
        Ok(())
    })();
    if let Err(err) = res
        && let Ok(mut st) = state.lock()
    {
        st.last_sync_status = err.user_message();
    }
}

pub(crate) fn push_or_replace_invite(queue: &mut Vec<CalendarEvent>, event: CalendarEvent) {
    if let Some(existing) = queue.iter_mut().find(|e| e.dedup_key == event.dedup_key) {
        *existing = event;
    } else {
        queue.push(event);
    }
}

fn record_account_status(
    state: &Arc<Mutex<MailServiceState>>,
    account_id: &str,
    status_text: String,
    healthy: bool,
    oauth_blocked: bool,
) {
    if let Ok(mut st) = state.lock() {
        st.account_statuses.insert(
            account_id.to_owned(),
            AccountRuntimeStatus {
                status_text,
                healthy,
                oauth_blocked,
            },
        );
    }
}

fn is_unsafe_login_hint(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("unsafe") || lower.contains("kefu.163.com") || lower.contains("kefu.126.com")
}

fn display_account_label(account: &MailAccountConfig) -> String {
    if account.label.trim().is_empty() {
        account.provider.display_name().to_owned()
    } else {
        account.label.trim().to_owned()
    }
}

fn resolve_remote_context(
    state: &Arc<Mutex<MailServiceState>>,
    vault: &Arc<dyn SecretVault>,
    account_id: &str,
) -> Option<(MailAccountConfig, Option<ProxyConfig>, String)> {
    let (account, proxy) = {
        let st = state.lock().ok()?;
        let acc = st
            .accounts
            .iter()
            .find(|a| a.account_id == account_id && a.enabled)?
            .clone();
        (acc, st.proxy.clone())
    };
    if detect_unsupported_outlook_account(&account).is_some() {
        return None;
    }
    let secret = vault.read_secret(account_id).ok().flatten()?;
    Some((account, proxy, secret))
}

fn effective_username(account: &MailAccountConfig) -> String {
    if account.username.trim().is_empty() {
        account.email.trim().to_owned()
    } else {
        account.username.trim().to_owned()
    }
}

fn sort_and_trim_cache(st: &mut MailServiceState) {
    st.messages.sort_by(|a, b| {
        b.summary
            .received_unix_secs
            .cmp(&a.summary.received_unix_secs)
            .then_with(|| b.summary.uid.cmp(&a.summary.uid))
    });
    if st.messages.len() > MAX_CACHED_MESSAGES {
        st.messages.truncate(MAX_CACHED_MESSAGES);
    }
}
