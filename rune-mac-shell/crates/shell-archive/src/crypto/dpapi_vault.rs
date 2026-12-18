//! Windows DPAPI-backed local password vault (`archive-keyring.bin`).
//!
//! Secrets are serialized in memory and immediately encrypted with `CryptProtectData`
//! (`CRYPTPROTECT_UI_FORBIDDEN`) using an application-scoped entropy tag before touching disk.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::model::{ArchiveError, ArchiveResult};

const VAULT_MAGIC: &[u8; 8] = b"NDVAULT1";
#[cfg(windows)]
const DPAPI_ENTROPY: &[u8] = b"NanoDock.NanoArchive.Vault.v1";

static NEXT_ID_SEQ: AtomicU64 = AtomicU64::new(1);

/// Single saved archive password entry stored inside the encrypted DPAPI vault.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultEntry {
    pub id: String,
    pub label: String,
    pub secret: String,
}

/// Returns the default per-user vault path: `%APPDATA%\rune-mac-shell\archive-keyring.bin`.
#[must_use]
pub fn default_vault_path() -> PathBuf {
    if let Some(appdata) = std::env::var_os("APPDATA") {
        PathBuf::from(appdata)
            .join("rune-mac-shell")
            .join("archive-keyring.bin")
    } else {
        std::env::temp_dir()
            .join("rune-mac-shell")
            .join("archive-keyring.bin")
    }
}

/// Per-user local password vault encrypted via Windows DPAPI.
#[derive(Debug, Clone)]
pub struct DpapiPasswordVault {
    path: PathBuf,
}

impl Default for DpapiPasswordVault {
    fn default() -> Self {
        Self::new()
    }
}

impl DpapiPasswordVault {
    /// Creates a vault handle backed by [`default_vault_path`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            path: default_vault_path(),
        }
    }

    /// Creates a vault handle backed by a custom file path (e.g. for isolated unit tests).
    #[must_use]
    pub fn with_path(path: PathBuf) -> Self {
        Self { path }
    }

    /// Returns the backing file path of this vault.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Loads and decrypts all saved password entries. Returns an empty list if the vault file does
    /// not exist yet.
    pub fn load(&self) -> ArchiveResult<Vec<VaultEntry>> {
        if !self.path.exists() {
            return Ok(Vec::new());
        }
        let raw = fs::read(&self.path)?;
        let Some(cipher) = raw.strip_prefix(VAULT_MAGIC) else {
            return Err(ArchiveError::CorruptArchive(
                "invalid password vault header".to_string(),
            ));
        };
        let plain = unprotect_bytes(cipher)?;
        serde_json::from_slice(&plain)
            .map_err(|err| ArchiveError::CorruptArchive(format!("vault JSON decode failed: {err}")))
    }

    /// Encrypts `entries` in memory with DPAPI and atomically replaces the vault file on disk.
    /// Plaintext JSON is never written to disk.
    pub fn save(&self, entries: &[VaultEntry]) -> ArchiveResult<()> {
        let plain = serde_json::to_vec(entries)
            .map_err(|err| ArchiveError::Other(format!("vault JSON encode failed: {err}")))?;
        let cipher = protect_bytes(&plain)?;

        let mut payload = Vec::with_capacity(VAULT_MAGIC.len() + cipher.len());
        payload.extend_from_slice(VAULT_MAGIC);
        payload.extend_from_slice(&cipher);

        atomic_write_bytes(&self.path, &payload)
    }

    /// Appends a new password entry, persists the encrypted vault, and returns the created entry.
    pub fn add_password(&self, label: String, secret: String) -> ArchiveResult<VaultEntry> {
        if secret.is_empty() {
            return Err(ArchiveError::Other(
                "password secret cannot be empty".to_string(),
            ));
        }
        let mut entries = self.load()?;
        let entry = VaultEntry {
            id: next_entry_id(),
            label,
            secret,
        };
        entries.push(entry.clone());
        self.save(&entries)?;
        Ok(entry)
    }

    /// Removes the entry matching `id`. Returns `Ok(true)` if an entry was removed.
    pub fn remove_password(&self, id: &str) -> ArchiveResult<bool> {
        let mut entries = self.load()?;
        let before = entries.len();
        entries.retain(|entry| entry.id != id);
        if entries.len() == before {
            return Ok(false);
        }
        self.save(&entries)?;
        Ok(true)
    }

    /// Deletes the vault file from disk if present.
    pub fn clear(&self) -> ArchiveResult<()> {
        match fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(ArchiveError::Io(err)),
        }
    }

    /// Returns deduplicated secrets in saved order for automatic encrypted-archive probing.
    #[must_use]
    pub fn auto_try_secrets(&self) -> Vec<String> {
        let Ok(entries) = self.load() else {
            return Vec::new();
        };
        let mut seen = HashSet::with_capacity(entries.len());
        let mut secrets = Vec::with_capacity(entries.len());
        for entry in entries {
            if !entry.secret.is_empty() && seen.insert(entry.secret.clone()) {
                secrets.push(entry.secret);
            }
        }
        secrets
    }
}

fn next_entry_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let seq = NEXT_ID_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("vault-{nanos:x}-{seq:x}")
}

fn atomic_write_bytes(path: &Path, data: &[u8]) -> ArchiveResult<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let seq = NEXT_ID_SEQ.fetch_add(1, Ordering::Relaxed);
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("archive-keyring.bin");
    let tmp_path = path.with_file_name(format!("{file_name}.{}.{seq}.tmp", std::process::id()));

    fs::write(&tmp_path, data)?;
    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(ArchiveError::Io(err));
    }
    Ok(())
}

#[cfg(windows)]
struct LocalAllocGuard(*mut u8);

#[cfg(windows)]
impl Drop for LocalAllocGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = windows::Win32::Foundation::LocalFree(Some(
                    windows::Win32::Foundation::HLOCAL(self.0.cast()),
                ));
            }
        }
    }
}

#[cfg(windows)]
fn protect_bytes(plain: &[u8]) -> ArchiveResult<Vec<u8>> {
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
    };
    use windows_core::PCWSTR;

    let in_len = u32::try_from(plain.len())
        .map_err(|_| ArchiveError::Other("vault payload exceeds 4 GiB".to_string()))?;
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: in_len,
        pbData: if in_len == 0 {
            std::ptr::null_mut()
        } else {
            plain.as_ptr().cast_mut()
        },
    };
    let entropy_blob = CRYPT_INTEGER_BLOB {
        cbData: DPAPI_ENTROPY.len() as u32,
        pbData: DPAPI_ENTROPY.as_ptr().cast_mut(),
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();

    unsafe {
        CryptProtectData(
            &in_blob,
            PCWSTR::null(),
            Some(&entropy_blob),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    }
    .map_err(|err| ArchiveError::Other(format!("DPAPI CryptProtectData failed: {err}")))?;

    let _guard = LocalAllocGuard(out_blob.pbData);
    if out_blob.pbData.is_null() || out_blob.cbData == 0 {
        return Ok(Vec::new());
    }
    let slice = unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize) };
    Ok(slice.to_vec())
}

#[cfg(windows)]
fn unprotect_bytes(cipher: &[u8]) -> ArchiveResult<Vec<u8>> {
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
    };

    let in_len = u32::try_from(cipher.len())
        .map_err(|_| ArchiveError::CorruptArchive("vault ciphertext exceeds 4 GiB".to_string()))?;
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: in_len,
        pbData: if in_len == 0 {
            std::ptr::null_mut()
        } else {
            cipher.as_ptr().cast_mut()
        },
    };
    let entropy_blob = CRYPT_INTEGER_BLOB {
        cbData: DPAPI_ENTROPY.len() as u32,
        pbData: DPAPI_ENTROPY.as_ptr().cast_mut(),
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();

    unsafe {
        CryptUnprotectData(
            &in_blob,
            None,
            Some(&entropy_blob),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    }
    .map_err(|err| ArchiveError::Other(format!("DPAPI CryptUnprotectData failed: {err}")))?;

    let _guard = LocalAllocGuard(out_blob.pbData);
    if out_blob.pbData.is_null() || out_blob.cbData == 0 {
        return Ok(Vec::new());
    }
    let slice = unsafe { std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize) };
    Ok(slice.to_vec())
}

#[cfg(not(windows))]
fn protect_bytes(_plain: &[u8]) -> ArchiveResult<Vec<u8>> {
    Err(ArchiveError::Other(
        "DPAPI password vault is only supported on Windows".to_string(),
    ))
}

#[cfg(not(windows))]
fn unprotect_bytes(_cipher: &[u8]) -> ArchiveResult<Vec<u8>> {
    Err(ArchiveError::Other(
        "DPAPI password vault is only supported on Windows".to_string(),
    ))
}
