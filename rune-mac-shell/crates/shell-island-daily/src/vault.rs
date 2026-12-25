//! Secure credential storage for remote calendar accounts backed by
//! `shell_win32::foundation::WindowsCredentialVault`, plus an in-memory vault for tests.

use std::collections::HashMap;
use std::sync::Mutex;

use shell_win32::foundation::{CredentialVaultError, WindowsCredentialVault};

/// Target name prefix stored inside Windows Credential Manager.
pub const VAULT_TARGET_PREFIX: &str = "NanoDock:IslandDaily:";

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
    fn store_secret(&self, account_id: &str, username: &str, secret: &str) -> Result<(), String> {
        let target = validate_target(account_id)?;
        WindowsCredentialVault::write_generic(&target, username, secret).map_err(|err| match err {
            CredentialVaultError::SecretTooLarge { .. } => {
                "日历密码/令牌长度超出系统凭据限制".to_owned()
            }
            CredentialVaultError::InvalidTarget => "日历账号标识不能为空".to_owned(),
            other => format!("保存日历凭据到 Windows 凭据管理器失败: {other}"),
        })
    }

    fn read_secret(&self, account_id: &str) -> Result<Option<String>, String> {
        let target = validate_target(account_id)?;
        WindowsCredentialVault::read_generic(&target).map_err(|err| match err {
            CredentialVaultError::InvalidUtf8 => {
                "Windows 凭据库中的日历密码编码损坏".to_owned()
            }
            other => format!("读取 Windows 凭据管理器失败: {other}"),
        })
    }

    fn delete_secret(&self, account_id: &str) -> Result<(), String> {
        let target = validate_target(account_id)?;
        WindowsCredentialVault::delete_generic(&target)
            .map_err(|err| format!("删除 Windows 凭据管理器记录失败: {err}"))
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
