//! Decoupled Multi-Account IMAP IDLE Mail & OTP Verification Code service crate for NanoIsland.
//!
//! Responsibilities:
//! - [`vault`]: Windows Credential Manager (`CredReadW` / `CredWriteW` / `CredDeleteW`) secret
//!   storage plus an in-memory [`MemoryVault`] for tests.
//! - [`otp`]: Chinese & English 4–8 character verification code extraction with false-positive
//!   filtering and 30/60/300s auto-hide privacy management.
//! - [`parser`]: RFC 2047 header decoding, MIME multipart parsing, remote-image-stripping HTML
//!   sanitization, and formal `.ics` `VEVENT` meeting invite extraction.
//! - [`imap_client`]: Pure Rust IMAPS (`TcpStream` + `native-tls`) lightweight client with HTTP
//!   CONNECT tunneling, `INBOX`-only fetching, `MOVE` trash/restore, `IDLE` + `DONE`, and
//!   Outlook/M365 OAuth rejection.
//! - [`service`]: [`MailService`] implementing [`shell_island_core::IslandServiceProvider`].

mod accounts_store;
mod html_sanitize;
mod ics;
mod imap_transport;
mod sync;

pub mod imap_client;
pub mod otp;
pub mod parser;
pub mod service;
pub mod vault;

#[cfg(test)]
mod tests;

pub use imap_client::{
    DEFAULT_FETCH_LIMIT, DEFAULT_IMAP_TIMEOUT, IdleEvent, ImapClient, ImapError, ImapSession,
    InboxStatus, ProxyConfig, RawImapMessage, default_trash_mailbox, detect_unsupported_outlook,
    resolve_host_port,
};
pub use otp::{OtpAutoHidePolicy, OtpPrivacyManager, display_otp_code, extract_otp};
pub use parser::{
    IcsInvite, ParsedMail, SanitizedHtml, decode_rfc2047, format_received_text, parse_ics_invites,
    parse_rfc822_message, sanitize_html_to_paragraphs,
};
pub use service::{
    DEFAULT_ACCOUNTS_FILE_NAME, MAX_CACHED_MESSAGES, MailService, default_accounts_storage_path,
};
pub use vault::{
    MemoryVault, SecretVault, VAULT_TARGET_PREFIX, VaultError, WindowsCredentialVault,
    credential_target_name,
};
