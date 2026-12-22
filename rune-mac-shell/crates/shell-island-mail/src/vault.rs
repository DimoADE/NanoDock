//! Secure credential storage backed by Windows Credential Manager (`CredReadW` / `CredWriteW` /
//! `CredDeleteW`), plus an in-memory vault for side-effect-free unit tests.

use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;

use windows::Win32::Foundation::{ERROR_NOT_FOUND, WIN32_ERROR};
use windows::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW,
    CredWriteW,
};
use windows::core::{PCWSTR, PWSTR};

/// Target name prefix stored inside Windows Credential Manager.
pub const VAULT_TARGET_PREFIX: &str = "NanoDock:IslandMail:";

/// Maximum UTF-8 byte length accepted for an authorization code / app password blob.
const MAX_SECRET_BYTES: usize = 2_560;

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

/// RAII wrapper ensuring pointers returned by `CredReadW` are always released via `CredFree`.
struct CredentialGuard(*mut CREDENTIALW);

impl Drop for CredentialGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` was allocated by `CredReadW` and has not yet been freed.
            unsafe { CredFree(self.0.cast()) };
            self.0 = std::ptr::null_mut();
        }
    }
}

fn to_wide_null(input: &str) -> Vec<u16> {
    input.encode_utf16().chain(std::iter::once(0)).collect()
}

fn validate_target(account_id: &str) -> Result<String, VaultError> {
    let trimmed = account_id.trim();
    if trimmed.is_empty() {
        return Err(VaultError::InvalidAccountId);
    }
    Ok(credential_target_name(trimmed))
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
        let mut secret_bytes = secret.as_bytes().to_vec();
        if secret_bytes.len() > MAX_SECRET_BYTES {
            secret_bytes.fill(0);
            return Err(VaultError::SecretTooLarge);
        }
        let blob_size = u32::try_from(secret_bytes.len()).map_err(|_| VaultError::SecretTooLarge)?;
        let mut target_wide = to_wide_null(&target);
        let mut user_wide = to_wide_null(username.trim());
        let blob_ptr = if secret_bytes.is_empty() {
            std::ptr::null_mut()
        } else {
            secret_bytes.as_mut_ptr()
        };

        let credential = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(target_wide.as_mut_ptr()),
            UserName: PWSTR(user_wide.as_mut_ptr()),
            CredentialBlobSize: blob_size,
            CredentialBlob: blob_ptr,
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };

        // SAFETY: All pointers inside `credential` point to valid local buffers that outlive the
        // synchronous `CredWriteW` call.
        let result = unsafe { CredWriteW(&credential, 0) };
        secret_bytes.fill(0);
        result.map_err(|err| VaultError::OsError(err.to_string()))
    }

    fn read_secret(&self, account_id: &str) -> Result<Option<String>, VaultError> {
        let target = validate_target(account_id)?;
        let target_wide = to_wide_null(&target);
        let mut raw_cred: *mut CREDENTIALW = std::ptr::null_mut();

        // SAFETY: `target_wide` is NUL-terminated UTF-16 and `raw_cred` is a valid out-pointer.
        let read_res = unsafe {
            CredReadW(
                PCWSTR(target_wide.as_ptr()),
                CRED_TYPE_GENERIC,
                None,
                &mut raw_cred,
            )
        };

        if let Err(err) = read_res {
            if WIN32_ERROR::from_error(&err) == Some(ERROR_NOT_FOUND) {
                return Ok(None);
            }
            return Err(VaultError::OsError(err.to_string()));
        }

        let guard = CredentialGuard(raw_cred);
        if guard.0.is_null() {
            return Ok(None);
        }

        // SAFETY: `CredReadW` succeeded with a non-null `CREDENTIALW` whose `CredentialBlob` is
        // valid for `CredentialBlobSize` bytes until `guard` drops.
        let blob_bytes: Vec<u8> = unsafe {
            let cred_ref = &*guard.0;
            if cred_ref.CredentialBlob.is_null() || cred_ref.CredentialBlobSize == 0 {
                Vec::new()
            } else {
                let len = cred_ref.CredentialBlobSize as usize;
                std::slice::from_raw_parts(cred_ref.CredentialBlob, len).to_vec()
            }
        };

        String::from_utf8(blob_bytes)
            .map(Some)
            .map_err(|_| VaultError::InvalidSecretEncoding)
    }

    fn delete_secret(&self, account_id: &str) -> Result<(), VaultError> {
        let target = validate_target(account_id)?;
        let target_wide = to_wide_null(&target);

        // SAFETY: `target_wide` is NUL-terminated UTF-16 for the duration of `CredDeleteW`.
        let del_res = unsafe { CredDeleteW(PCWSTR(target_wide.as_ptr()), CRED_TYPE_GENERIC, None) };
        match del_res {
            Ok(()) => Ok(()),
            Err(err) if WIN32_ERROR::from_error(&err) == Some(ERROR_NOT_FOUND) => Ok(()),
            Err(err) => Err(VaultError::OsError(err.to_string())),
        }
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
        if secret.len() > MAX_SECRET_BYTES {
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
