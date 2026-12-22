//! Secure credential storage backed by Windows Credential Manager and DPAPI-encrypted
//! session files so API keys, cookies, and OAuth tokens are never written in plaintext.

use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STD;
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{ERROR_NOT_FOUND, HLOCAL, LocalFree};
use windows::Win32::Security::Credentials::{
    CRED_MAX_CREDENTIAL_BLOB_SIZE, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW,
    CredDeleteW, CredFree, CredReadW, CredWriteW,
};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};
use windows::core::{PCWSTR, PWSTR};

/// Target name prefix for entries stored in Windows Credential Manager.
pub const CREDENTIAL_TARGET_PREFIX: &str = "NanoDock:IslandAI:";
const SESSION_ENVELOPE_VERSION: u32 = 1;
const DPAPI_SCOPE_TAG: &str = "nanodock-island-ai-v1";

/// Structured secret payload for an AI account (API key, browser cookie, token, extra headers).
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiSecretPayload {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cookie: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access_token: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra_headers: Vec<(String, String)>,
}

impl AiSecretPayload {
    /// Creates a payload holding only an API key.
    pub fn with_api_key(key: impl Into<String>) -> Self {
        Self {
            api_key: Some(key.into()),
            ..Self::default()
        }
    }

    /// Creates a payload holding an encrypted session cookie / access token pair.
    pub fn with_session(cookie: Option<String>, access_token: Option<String>) -> Self {
        Self {
            cookie,
            access_token,
            ..Self::default()
        }
    }

    /// Returns `true` when no secret fields are populated.
    pub fn is_empty(&self) -> bool {
        self.api_key.as_deref().is_none_or(|s| s.trim().is_empty())
            && self.cookie.as_deref().is_none_or(|s| s.trim().is_empty())
            && self
                .access_token
                .as_deref()
                .is_none_or(|s| s.trim().is_empty())
            && self.extra_headers.is_empty()
    }

    /// Returns the preferred bearer credential (`api_key` first, then `access_token`).
    pub fn bearer_or_key(&self) -> Option<&str> {
        self.api_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.access_token
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
    }

    /// Returns the non-empty cookie header value if configured.
    pub fn cookie_value(&self) -> Option<&str> {
        self.cookie
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }
}

impl fmt::Debug for AiSecretPayload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AiSecretPayload")
            .field("has_api_key", &self.api_key.is_some())
            .field("has_cookie", &self.cookie.is_some())
            .field("has_access_token", &self.access_token.is_some())
            .field("extra_header_count", &self.extra_headers.len())
            .finish()
    }
}

/// On-disk DPAPI ciphertext envelope. Never contains plaintext secrets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EncryptedSessionEnvelope {
    pub version: u32,
    pub scope: String,
    pub ciphertext_b64: String,
}

/// Formats the Windows Credential Manager target key for an account.
pub fn credential_target_name(account_id: &str) -> String {
    format!("{CREDENTIAL_TARGET_PREFIX}{}", account_id.trim())
}

fn to_wide_null(input: &str) -> Vec<u16> {
    input.encode_utf16().chain(std::iter::once(0)).collect()
}

fn account_entropy(account_id: &str) -> Vec<u8> {
    format!("{DPAPI_SCOPE_TAG}:{}", account_id.trim()).into_bytes()
}

fn sanitize_account_filename(account_id: &str) -> String {
    let cleaned: String = account_id
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "default".to_owned()
    } else {
        cleaned
    }
}

struct LocalMemGuard(*mut u8);

impl Drop for LocalMemGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = LocalFree(Some(HLOCAL(self.0.cast())));
            }
        }
    }
}

struct CredPointerGuard(*mut CREDENTIALW);

impl Drop for CredPointerGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CredFree(self.0.cast());
            }
        }
    }
}

/// Encrypts bytes using Windows DPAPI (`CryptProtectData`, current-user scope, no UI prompt).
pub fn dpapi_protect(plaintext: &[u8], entropy: Option<&[u8]>) -> Result<Vec<u8>, String> {
    let mut in_buf = plaintext.to_vec();
    let in_len = u32::try_from(in_buf.len())
        .map_err(|_| "DPAPI plaintext exceeds maximum supported length".to_owned())?;
    let data_in = CRYPT_INTEGER_BLOB {
        cbData: in_len,
        pbData: in_buf.as_mut_ptr(),
    };

    let mut entropy_buf = entropy.map(<[u8]>::to_vec);
    let entropy_blob = match entropy_buf.as_mut() {
        Some(buf) => {
            let len = u32::try_from(buf.len())
                .map_err(|_| "DPAPI entropy exceeds maximum supported length".to_owned())?;
            Some(CRYPT_INTEGER_BLOB {
                cbData: len,
                pbData: buf.as_mut_ptr(),
            })
        }
        None => None,
    };

    let mut data_out = CRYPT_INTEGER_BLOB::default();
    let res = unsafe {
        CryptProtectData(
            &data_in,
            PCWSTR::null(),
            entropy_blob
                .as_ref()
                .map(|blob| blob as *const CRYPT_INTEGER_BLOB),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut data_out,
        )
    };
    in_buf.fill(0);
    if let Some(buf) = entropy_buf.as_mut() {
        buf.fill(0);
    }
    res.map_err(|e| format!("DPAPI protect failed: {e}"))?;

    let _guard = LocalMemGuard(data_out.pbData);
    if data_out.pbData.is_null() || data_out.cbData == 0 {
        return Ok(Vec::new());
    }
    let out_bytes =
        unsafe { std::slice::from_raw_parts(data_out.pbData, data_out.cbData as usize) }.to_vec();
    Ok(out_bytes)
}

/// Decrypts bytes previously protected by [`dpapi_protect`].
pub fn dpapi_unprotect(ciphertext: &[u8], entropy: Option<&[u8]>) -> Result<Vec<u8>, String> {
    let mut in_buf = ciphertext.to_vec();
    let in_len = u32::try_from(in_buf.len())
        .map_err(|_| "DPAPI ciphertext exceeds maximum supported length".to_owned())?;
    let data_in = CRYPT_INTEGER_BLOB {
        cbData: in_len,
        pbData: in_buf.as_mut_ptr(),
    };

    let mut entropy_buf = entropy.map(<[u8]>::to_vec);
    let entropy_blob = match entropy_buf.as_mut() {
        Some(buf) => {
            let len = u32::try_from(buf.len())
                .map_err(|_| "DPAPI entropy exceeds maximum supported length".to_owned())?;
            Some(CRYPT_INTEGER_BLOB {
                cbData: len,
                pbData: buf.as_mut_ptr(),
            })
        }
        None => None,
    };

    let mut data_out = CRYPT_INTEGER_BLOB::default();
    let res = unsafe {
        CryptUnprotectData(
            &data_in,
            None,
            entropy_blob
                .as_ref()
                .map(|blob| blob as *const CRYPT_INTEGER_BLOB),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut data_out,
        )
    };
    if let Some(buf) = entropy_buf.as_mut() {
        buf.fill(0);
    }
    res.map_err(|e| format!("DPAPI unprotect failed: {e}"))?;

    let _guard = LocalMemGuard(data_out.pbData);
    if data_out.pbData.is_null() || data_out.cbData == 0 {
        return Ok(Vec::new());
    }
    let slice = unsafe { std::slice::from_raw_parts(data_out.pbData, data_out.cbData as usize) };
    let out_bytes = slice.to_vec();
    unsafe {
        std::ptr::write_bytes(data_out.pbData, 0, data_out.cbData as usize);
    }
    Ok(out_bytes)
}

/// Stores a secret string in Windows Credential Manager (`CRED_TYPE_GENERIC`).
pub fn write_windows_credential(
    account_id: &str,
    username: &str,
    secret: &str,
) -> Result<(), String> {
    let mut secret_bytes = secret.as_bytes().to_vec();
    if secret_bytes.len() > CRED_MAX_CREDENTIAL_BLOB_SIZE as usize {
        secret_bytes.fill(0);
        return Err(format!(
            "secret exceeds Windows Credential Manager {} byte limit",
            CRED_MAX_CREDENTIAL_BLOB_SIZE
        ));
    }
    let mut target_wide = to_wide_null(&credential_target_name(account_id));
    let mut user_wide = to_wide_null(username);
    let cred = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR::from_raw(target_wide.as_mut_ptr()),
        UserName: PWSTR::from_raw(user_wide.as_mut_ptr()),
        CredentialBlobSize: secret_bytes.len() as u32,
        CredentialBlob: secret_bytes.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };

    let res = unsafe { CredWriteW(&cred, 0) };
    secret_bytes.fill(0);
    res.map_err(|e| format!("CredWriteW failed: {e}"))
}

/// Reads a generic secret string from Windows Credential Manager (`Ok(None)` when absent).
pub fn read_windows_credential(account_id: &str) -> Result<Option<String>, String> {
    let target_wide = to_wide_null(&credential_target_name(account_id));
    let mut cred_ptr: *mut CREDENTIALW = std::ptr::null_mut();
    let res = unsafe {
        CredReadW(
            PCWSTR::from_raw(target_wide.as_ptr()),
            CRED_TYPE_GENERIC,
            None,
            &mut cred_ptr,
        )
    };
    if let Err(err) = res {
        if err.code() == ERROR_NOT_FOUND.to_hresult() {
            return Ok(None);
        }
        return Err(format!("CredReadW failed: {err}"));
    }
    let _guard = CredPointerGuard(cred_ptr);
    if cred_ptr.is_null() {
        return Ok(None);
    }
    let cred = unsafe { &*cred_ptr };
    if cred.CredentialBlob.is_null() || cred.CredentialBlobSize == 0 {
        return Ok(Some(String::new()));
    }
    let raw = unsafe {
        std::slice::from_raw_parts(cred.CredentialBlob, cred.CredentialBlobSize as usize)
    };
    let secret = String::from_utf8(raw.to_vec())
        .map_err(|_| "stored Windows credential is not valid UTF-8".to_owned())?;
    Ok(Some(secret))
}

/// Deletes a stored entry from Windows Credential Manager (idempotent when missing).
pub fn delete_windows_credential(account_id: &str) -> Result<(), String> {
    let target_wide = to_wide_null(&credential_target_name(account_id));
    let res = unsafe {
        CredDeleteW(
            PCWSTR::from_raw(target_wide.as_ptr()),
            CRED_TYPE_GENERIC,
            None,
        )
    };
    match res {
        Ok(()) => Ok(()),
        Err(err) if err.code() == ERROR_NOT_FOUND.to_hresult() => Ok(()),
        Err(err) => Err(format!("CredDeleteW failed: {err}")),
    }
}

/// Encrypts `payload` with DPAPI and writes only the Base64 ciphertext envelope to `path`.
pub fn write_encrypted_session_file(
    path: &Path,
    account_id: &str,
    payload: &AiSecretPayload,
) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create encrypted session directory: {e}"))?;
    }
    let mut json_bytes = serde_json::to_vec(payload)
        .map_err(|e| format!("failed to serialize secret payload: {e}"))?;
    let entropy = account_entropy(account_id);
    let cipher = dpapi_protect(&json_bytes, Some(&entropy));
    json_bytes.fill(0);
    let cipher = cipher?;

    let envelope = EncryptedSessionEnvelope {
        version: SESSION_ENVELOPE_VERSION,
        scope: DPAPI_SCOPE_TAG.to_owned(),
        ciphertext_b64: BASE64_STD.encode(&cipher),
    };
    let encoded = serde_json::to_vec_pretty(&envelope)
        .map_err(|e| format!("failed to encode encrypted session envelope: {e}"))?;

    let tmp_path = path.with_extension("dpapi.tmp");
    fs::write(&tmp_path, &encoded)
        .map_err(|e| format!("failed writing staging session file: {e}"))?;
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("failed finalizing encrypted session file: {err}"));
    }
    Ok(())
}

/// Reads and decrypts a DPAPI session file created by [`write_encrypted_session_file`].
pub fn read_encrypted_session_file(
    path: &Path,
    account_id: &str,
) -> Result<Option<AiSecretPayload>, String> {
    if !path.is_file() {
        return Ok(None);
    }
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("failed reading encrypted session file: {e}"))?;
    let envelope: EncryptedSessionEnvelope = serde_json::from_str(&raw)
        .map_err(|e| format!("invalid encrypted session envelope: {e}"))?;
    if envelope.version != SESSION_ENVELOPE_VERSION || envelope.scope != DPAPI_SCOPE_TAG {
        return Err("unsupported encrypted session envelope version or scope".to_owned());
    }
    let cipher = BASE64_STD
        .decode(envelope.ciphertext_b64.trim())
        .map_err(|e| format!("corrupt encrypted session base64: {e}"))?;
    let entropy = account_entropy(account_id);
    let mut plain = dpapi_unprotect(&cipher, Some(&entropy))?;
    let parsed = serde_json::from_slice::<AiSecretPayload>(&plain)
        .map_err(|e| format!("failed parsing decrypted secret payload: {e}"));
    plain.fill(0);
    parsed.map(Some)
}

/// Abstraction over credential storage so adapters remain decoupled and testable.
pub trait CredentialStore: Send + Sync {
    fn load_secret(&self, account_id: &str) -> Result<Option<AiSecretPayload>, String>;
    fn save_secret(&self, account_id: &str, payload: &AiSecretPayload) -> Result<(), String>;
    fn delete_secret(&self, account_id: &str) -> Result<(), String>;
}

/// Production Windows credential store combining DPAPI encrypted session files and Credential Manager.
#[derive(Debug, Clone)]
pub struct WindowsCredentialStore {
    session_dir: PathBuf,
}

impl WindowsCredentialStore {
    /// Creates a store rooted at `%LOCALAPPDATA%\NanoDock\island-ai\sessions`.
    pub fn new() -> Self {
        Self {
            session_dir: Self::default_session_dir(),
        }
    }

    /// Creates a store using a custom directory for DPAPI-encrypted session files.
    pub fn with_session_dir(session_dir: PathBuf) -> Self {
        Self { session_dir }
    }

    /// Returns the default per-user directory for DPAPI-encrypted session envelopes.
    pub fn default_session_dir() -> PathBuf {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("NanoDock")
            .join("island-ai")
            .join("sessions")
    }

    /// Resolves the encrypted session file path for `account_id`.
    pub fn session_file_path(&self, account_id: &str) -> PathBuf {
        self.session_dir
            .join(format!("{}.dpapi.json", sanitize_account_filename(account_id)))
    }
}

impl Default for WindowsCredentialStore {
    fn default() -> Self {
        Self::new()
    }
}

impl CredentialStore for WindowsCredentialStore {
    fn load_secret(&self, account_id: &str) -> Result<Option<AiSecretPayload>, String> {
        let session_path = self.session_file_path(account_id);
        if let Some(payload) = read_encrypted_session_file(&session_path, account_id)? {
            return Ok(Some(payload));
        }
        if let Some(raw_key) = read_windows_credential(account_id)? {
            if let Ok(structured) = serde_json::from_str::<AiSecretPayload>(&raw_key) {
                return Ok(Some(structured));
            }
            return Ok(Some(AiSecretPayload::with_api_key(raw_key)));
        }
        Ok(None)
    }

    fn save_secret(&self, account_id: &str, payload: &AiSecretPayload) -> Result<(), String> {
        let session_path = self.session_file_path(account_id);
        write_encrypted_session_file(&session_path, account_id, payload)?;
        if let Some(api_key) = payload.api_key.as_deref().filter(|k| !k.trim().is_empty())
            && api_key.len() <= CRED_MAX_CREDENTIAL_BLOB_SIZE as usize
        {
            let _ = write_windows_credential(account_id, "NanoDockAI", api_key);
        }
        Ok(())
    }

    fn delete_secret(&self, account_id: &str) -> Result<(), String> {
        let session_path = self.session_file_path(account_id);
        if session_path.is_file() {
            fs::remove_file(&session_path)
                .map_err(|e| format!("failed removing encrypted session file: {e}"))?;
        }
        delete_windows_credential(account_id)
    }
}

/// In-memory [`CredentialStore`] for deterministic unit tests and ephemeral sessions.
#[derive(Debug, Default)]
pub struct MemoryCredentialStore {
    secrets: RwLock<HashMap<String, AiSecretPayload>>,
}

impl MemoryCredentialStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl CredentialStore for MemoryCredentialStore {
    fn load_secret(&self, account_id: &str) -> Result<Option<AiSecretPayload>, String> {
        let guard = self
            .secrets
            .read()
            .map_err(|_| "credential lock poisoned".to_owned())?;
        Ok(guard.get(account_id).cloned())
    }

    fn save_secret(&self, account_id: &str, payload: &AiSecretPayload) -> Result<(), String> {
        let mut guard = self
            .secrets
            .write()
            .map_err(|_| "credential lock poisoned".to_owned())?;
        guard.insert(account_id.to_owned(), payload.clone());
        Ok(())
    }

    fn delete_secret(&self, account_id: &str) -> Result<(), String> {
        let mut guard = self
            .secrets
            .write()
            .map_err(|_| "credential lock poisoned".to_owned())?;
        guard.remove(account_id);
        Ok(())
    }
}
