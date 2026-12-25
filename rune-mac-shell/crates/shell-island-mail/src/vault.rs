//! Secure credential storage backed by `shell_win32::foundation::WindowsCredentialVault`,
//! plus an in-memory vault for side-effect-free unit tests.

use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;

use shell_win32::foundation::{
    CredentialVaultError, MAX_CREDENTIAL_BLOB_BYTES,
    WindowsCredentialVault as FoundationCredentialVault,
};

/// Target name prefix stored inside Windows Credential Manager.
pub const VAULT_TARGET_PREFIX: &str = "NanoDock:IslandMail:";

/// Builds the canonical Windows Credential Manager target name for an account.
pub fn credential_target_name(account_id: &str) -> String {
    format!("{VAULT_TARGET_PREFIX}{}", account_id.trim())
}

/// Errors produced when reading, writing, or deleting mailbox secrets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VaultError {
    InvalidAccountId,
    SecretTooLarge,
    InvalidSecretEncoding,
    OsError(String),
}

impl fmt::Display for VaultError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidAccountId => write!(f, "邮箱账号标识不能为空"),
            Self::SecretTooLarge => write!(f, "邮箱授权码长度超出系统凭据限制"),
            Self::InvalidSecretEncoding => write!(f, "系统凭据库中的授权码编码损坏"),
            Self::OsError(msg) => write!(f, "Windows 凭据管理器调用失败: {msg}"),
        }
    }
}

impl std::error::Error for VaultError {}

/// Abstract secret storage contract so mail services never persist plaintext credentials to disk.
pub trait SecretVault: Send + Sync {
    fn store_secret(&self, account_id: &str, username: &str, secret: &str)
    -> Result<(), VaultError>;
    fn read_secret(&self, account_id: &str) -> Result<Option<String>, VaultError>;
    fn delete_secret(&self, account_id: &str) -> Result<(), VaultError>;
}

fn validate_target(account_id: &str) -> Result<String, VaultError> {
    let trimmed = account_id.trim();
    if trimmed.is_empty() {
        return Err(VaultError::InvalidAccountId);
    }
    Ok(credential_target_name(trimmed))
}

fn map_foundation_err(err: CredentialVaultError) -> VaultError {
    match err {
        CredentialVaultError::InvalidTarget => VaultError::InvalidAccountId,
        CredentialVaultError::SecretTooLarge { .. } => VaultError::SecretTooLarge,
        CredentialVaultError::InvalidUtf8 => VaultError::InvalidSecretEncoding,
        CredentialVaultError::OsError(msg) => VaultError::OsError(msg),
    }
}

/// Production vault storing mailbox authorization codes in the current user's Windows Credential
/// Manager under `NanoDock:IslandMail:<account_id>`.
#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsCredentialVault;

impl SecretVault for WindowsCredentialVault {
    fn store_secret(
        &self,
        account_id: &str,
        username: &str,
        secret: &str,
    ) -> Result<(), VaultError> {
        let target = validate_target(account_id)?;
        FoundationCredentialVault::write_generic(&target, username, secret)
            .map_err(map_foundation_err)
    }

    fn read_secret(&self, account_id: &str) -> Result<Option<String>, VaultError> {
        let target = validate_target(account_id)?;
        FoundationCredentialVault::read_generic(&target).map_err(map_foundation_err)
    }

    fn delete_secret(&self, account_id: &str) -> Result<(), VaultError> {
        let target = validate_target(account_id)?;
        FoundationCredentialVault::delete_generic(&target).map_err(map_foundation_err)
    }
}

/// Side-effect-free in-memory credential vault for unit tests.
#[derive(Debug, Default)]
pub struct MemoryVault {
    entries: Mutex<HashMap<String, (String, String)>>,
}

impl MemoryVault {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.entries.lock().map(|guard| guard.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl SecretVault for MemoryVault {
    fn store_secret(
        &self,
        account_id: &str,
        username: &str,
        secret: &str,
    ) -> Result<(), VaultError> {
        let target = validate_target(account_id)?;
        if secret.len() > MAX_CREDENTIAL_BLOB_BYTES {
            return Err(VaultError::SecretTooLarge);
        }
        let mut guard = self
            .entries
            .lock()
            .map_err(|_| VaultError::OsError("memory vault lock poisoned".to_owned()))?;
        guard.insert(target, (username.trim().to_owned(), secret.to_owned()));
        Ok(())
    }

    fn read_secret(&self, account_id: &str) -> Result<Option<String>, VaultError> {
        let target = validate_target(account_id)?;
        let guard = self
            .entries
            .lock()
            .map_err(|_| VaultError::OsError("memory vault lock poisoned".to_owned()))?;
        Ok(guard.get(&target).map(|(_, secret)| secret.clone()))
    }

    fn delete_secret(&self, account_id: &str) -> Result<(), VaultError> {
        let target = validate_target(account_id)?;
        let mut guard = self
            .entries
            .lock()
            .map_err(|_| VaultError::OsError("memory vault lock poisoned".to_owned()))?;
        guard.remove(&target);
        Ok(())
    }
}
