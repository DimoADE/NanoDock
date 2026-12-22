//! Synchronous IMAPS ingestion and remote action sync helpers used by [`crate::service::MailService`].

use std::sync::{Arc, Mutex};

use shell_island_core::{
    CalendarEvent, IslandAlertBanner, IslandAlertKind, MailAccountConfig, MailDetail, MailSummary,
    OtpCard,
};

use crate::imap_client::{
    DEFAULT_FETCH_LIMIT, DEFAULT_IMAP_TIMEOUT, ImapClient, ImapError, ProxyConfig,
    default_trash_mailbox, detect_unsupported_outlook, resolve_host_port,
};
use crate::parser::parse_rfc822_message;
use crate::service::{CachedMessage, MAX_CACHED_MESSAGES, MailServiceState};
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
            Ok(()) => connected += 1,
            Err(err) => last_error = Some(err.user_message()),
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

fn sync_single_account(
    state: &Arc<Mutex<MailServiceState>>,
    vault: &Arc<dyn SecretVault>,
    account: &MailAccountConfig,
    proxy: Option<&ProxyConfig>,
) -> Result<(), ImapError> {
    let (host, _) = resolve_host_port(account);
    if let Some(reason) = detect_unsupported_outlook(&host, &account.email) {
        return Err(ImapError::OAuthUnsupported(reason));
    }
    let secret = vault
        .read_secret(&account.account_id)
        .map_err(|e| ImapError::AuthFailed(e.to_string()))?
        .ok_or_else(|| ImapError::AuthFailed("未找到邮箱授权码，请重新保存凭据".to_owned()))?;

    let mut client = ImapClient::connect(account, proxy, DEFAULT_IMAP_TIMEOUT)?;
    let username = effective_username(account);
    client.login(&username, &secret)?;
    client.send_client_id();
    let inbox = client.select_inbox()?;
    let raw_messages = client.fetch_recent_messages(inbox.exists, DEFAULT_FETCH_LIMIT)?;
    client.logout();

    let label = if account.label.trim().is_empty() {
        account.provider.display_name().to_owned()
    } else {
        account.label.clone()
    };

    for raw in raw_messages {
        let Ok(mut st) = state.lock() else {
            break;
        };
        let _ = insert_parsed_message(
            &mut st,
            &account.account_id,
            &label,
            raw.uid,
            !raw.seen,
            &raw.raw_rfc822,
        );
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
        otp_code: parsed.otp_code.clone(),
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
        otp_code: parsed.otp_code.clone(),
        has_calendar_invite: !parsed.invites.is_empty(),
    };

    if let Some(code) = &parsed.otp_code {
        let card = OtpCard {
            mail_id: mail_id.clone(),
            account_id: account_id.to_owned(),
            code: code.clone(),
            sender: summary.sender.clone(),
            subject: summary.subject.clone(),
            received_unix_secs: summary.received_unix_secs,
            auto_hide_remaining_secs: st.otp_manager.policy().as_secs(),
            masked: false,
        };
        st.otp_manager.activate(card);
        st.alerts.push(IslandAlertBanner {
            id: format!("otp:{mail_id}"),
            kind: IslandAlertKind::OtpVerification,
            title: format!("验证码 {code}"),
            body: format!("{} · {}", summary.sender, summary.subject),
            action_label: Some(format!("复制 {code}")),
            action_payload: Some(format!("copy_otp:{code}")),
            ttl_secs: st.otp_manager.policy().as_secs().min(30),
        });
    } else if !st.otp_only_notify && unread {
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
    sort_and_trim_cache(st);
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
        let username = effective_username(&account);
        client.login(&username, &secret)?;
        client.send_client_id();
        client.select_inbox()?;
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
        let username = effective_username(&account);
        client.login(&username, &secret)?;
        client.send_client_id();
        client.select_inbox()?;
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
