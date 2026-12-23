//! Secure credential storage for remote calendar accounts backed by Windows Credential Manager
//! (`CredReadW` / `CredWriteW` / `CredDeleteW`), plus an in-memory vault for side-effect-free tests.

use std::collections::HashMap;
use std::sync::Mutex;

use windows::Win32::Foundation::{ERROR_NOT_FOUND, WIN32_ERROR};
use windows::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW,
    CredWriteW,
};
use windows::core::{PCWSTR, PWSTR};

/// Target name prefix stored inside Windows Credential Manager.
pub const VAULT_TARGET_PREFIX: &str = "NanoDock:IslandDaily:";

const MAX_SECRET_BYTES: usize = 2_560;

/// Builds the canonical Windows Credential Manager target name for a calendar account.
pub fn credential_target_name(account_id: &str) -> String {
    format!("{VAULT_TARGET_PREFIX}{}", account_id.trim())
}

/// Abstract secret storage contract so `DailyService` never persists plaintext passwords to JSON.
pub trait CalendarSecretVault: Send + Sync {
    fn store_secret(&self, account_id: &str, username: &str, secret: &str) -> Result<(), String>;
    fn read_secret(&self, account_id: &str) -> Result<Option<String>, String>;
    fn delete_secret(&self, account_id: &str) -> Result<(), String>;
}

struct CredentialGuard(*mut CREDENTIALW);

impl Drop for CredentialGuard {
    #[allow(unsafe_code)]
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

fn validate_target(account_id: &str) -> Result<String, String> {
    let trimmed = account_id.trim();
    if trimmed.is_empty() {
        return Err("日历账号标识不能为空".to_owned());
    }
    Ok(credential_target_name(trimmed))
}

/// Production vault storing remote calendar passwords/tokens in Windows Credential Manager
/// under `NanoDock:IslandDaily:<account_id>`.
#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsCalendarVault;

impl CalendarSecretVault for WindowsCalendarVault {
    #[allow(unsafe_code)]
    fn store_secret(&self, account_id: &str, username: &str, secret: &str) -> Result<(), String> {
        let target = validate_target(account_id)?;
        let mut secret_bytes = secret.as_bytes().to_vec();
        if secret_bytes.len() > MAX_SECRET_BYTES {
            secret_bytes.fill(0);
            return Err("日历密码/令牌长度超出系统凭据限制".to_owned());
        }
        let blob_size = u32::try_from(secret_bytes.len())
            .map_err(|_| "日历密码/令牌长度超出系统凭据限制".to_owned())?;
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

        // SAFETY: All pointers inside `credential` point to valid local buffers outliving the call.
        let result = unsafe { CredWriteW(&credential, 0) };
        secret_bytes.fill(0);
        result.map_err(|e| format!("保存日历凭据到 Windows 凭据管理器失败: {e}"))
    }

    #[allow(unsafe_code)]
    fn read_secret(&self, account_id: &str) -> Result<Option<String>, String> {
        let target = validate_target(account_id)?;
        let target_wide = to_wide_null(&target);
        let mut cred_ptr: *mut CREDENTIALW = std::ptr::null_mut();

        // SAFETY: `target_wide` is NUL-terminated and `cred_ptr` receives an owned allocation.
        let status = unsafe {
            CredReadW(
                PCWSTR(target_wide.as_ptr()),
                CRED_TYPE_GENERIC,
                Some(0),
                &mut cred_ptr,
            )
        };
        if let Err(err) = status {
            if err.code() == ERROR_NOT_FOUND.to_hresult() {
                return Ok(None);
            }
            return Err(format!("读取 Windows 凭据管理器失败: {err}"));
        }
        if cred_ptr.is_null() {
            return Ok(None);
        }
        let _guard = CredentialGuard(cred_ptr);
        // SAFETY: `cred_ptr` is non-null and initialized by `CredReadW` until `_guard` drops.
        let cred = unsafe { &*cred_ptr };
        if cred.CredentialBlob.is_null() || cred.CredentialBlobSize == 0 {
            return Ok(Some(String::new()));
        }
        let len = cred.CredentialBlobSize as usize;
        // SAFETY: `CredentialBlob` is valid for `len` bytes per `CredReadW` contract.
        let bytes = unsafe { std::slice::from_raw_parts(cred.CredentialBlob, len) };
        let secret = String::from_utf8(bytes.to_vec())
            .map_err(|_| "Windows 凭据库中的日历密码编码损坏".to_owned())?;
        Ok(Some(secret))
    }

    #[allow(unsafe_code)]
    fn delete_secret(&self, account_id: &str) -> Result<(), String> {
        let target = validate_target(account_id)?;
        let target_wide = to_wide_null(&target);
        // SAFETY: `target_wide` is NUL-terminated for the duration of `CredDeleteW`.
        let status = unsafe { CredDeleteW(PCWSTR(target_wide.as_ptr()), CRED_TYPE_GENERIC, Some(0)) };
        if let Err(err) = status {
            if err.code() == WIN32_ERROR(ERROR_NOT_FOUND.0).to_hresult() {
                return Ok(());
            }
            return Err(format!("删除 Windows 凭据管理器记录失败: {err}"));
        }
        Ok(())
    }
}

/// Side-effect-free in-memory secret vault used by `DailyService::new_in_memory()` and tests.
#[derive(Debug, Default)]
pub struct MemoryCalendarVault {
    entries: Mutex<HashMap<String, String>>,
}

impl MemoryCalendarVault {
    pub fn new() -> Self {
        Self::default()
    }
}

impl CalendarSecretVault for MemoryCalendarVault {
    fn store_secret(&self, account_id: &str, _username: &str, secret: &str) -> Result<(), String> {
        let target = validate_target(account_id)?;
        let mut guard = self
            .entries
            .lock()
            .map_err(|_| "内存凭据库锁异常".to_owned())?;
        guard.insert(target, secret.to_owned());
        Ok(())
    }

    fn read_secret(&self, account_id: &str) -> Result<Option<String>, String> {
        let target = validate_target(account_id)?;
        let guard = self
            .entries
            .lock()
            .map_err(|_| "内存凭据库锁异常".to_owned())?;
        Ok(guard.get(&target).cloned())
    }

    fn delete_secret(&self, account_id: &str) -> Result<(), String> {
        let target = validate_target(account_id)?;
        let mut guard = self
            .entries
            .lock()
            .map_err(|_| "内存凭据库锁异常".to_owned())?;
        guard.remove(&target);
        Ok(())
    }
}
