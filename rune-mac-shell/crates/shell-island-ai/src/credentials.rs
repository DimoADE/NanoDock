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
use shell_win32::foundation::{
    MAX_CREDENTIAL_BLOB_BYTES, WindowsCredentialVault, atomic_write_bytes,
    dpapi_protect as foundation_dpapi_protect, dpapi_unprotect as foundation_dpapi_unprotect,
    zeroize_bytes,
};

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

/// Encrypts bytes using Windows DPAPI (`CryptProtectData`, current-user scope, no UI prompt).
pub fn dpapi_protect(plaintext: &[u8], entropy: Option<&[u8]>) -> Result<Vec<u8>, String> {
    foundation_dpapi_protect(plaintext, entropy).map_err(|e| format!("DPAPI protect failed: {e}"))
}

/// Decrypts bytes previously protected by [`dpapi_protect`].
pub fn dpapi_unprotect(ciphertext: &[u8], entropy: Option<&[u8]>) -> Result<Vec<u8>, String> {
    foundation_dpapi_unprotect(ciphertext, entropy)
        .map_err(|e| format!("DPAPI unprotect failed: {e}"))
}

/// Stores a secret string in Windows Credential Manager (`CRED_TYPE_GENERIC`).
pub fn write_windows_credential(
    account_id: &str,
    username: &str,
    secret: &str,
) -> Result<(), String> {
    WindowsCredentialVault::write_generic(&credential_target_name(account_id), username, secret)
        .map_err(|e| e.to_string())
}

/// Reads a generic secret string from Windows Credential Manager (`Ok(None)` when absent).
pub fn read_windows_credential(account_id: &str) -> Result<Option<String>, String> {
    WindowsCredentialVault::read_generic(&credential_target_name(account_id))
        .map_err(|e| e.to_string())
}

/// Deletes a stored entry from Windows Credential Manager (idempotent when missing).
pub fn delete_windows_credential(account_id: &str) -> Result<(), String> {
    WindowsCredentialVault::delete_generic(&credential_target_name(account_id))
        .map_err(|e| e.to_string())
}

/// Encrypts `payload` with DPAPI and writes only the Base64 ciphertext envelope to `path`.
pub fn write_encrypted_session_file(
    path: &Path,
    account_id: &str,
    payload: &AiSecretPayload,
) -> Result<(), String> {
    let mut json_bytes = serde_json::to_vec(payload)
        .map_err(|e| format!("failed to serialize secret payload: {e}"))?;
    let entropy = account_entropy(account_id);
    let cipher = dpapi_protect(&json_bytes, Some(&entropy));
    zeroize_bytes(&mut json_bytes);
    let cipher = cipher?;

    let envelope = EncryptedSessionEnvelope {
        version: SESSION_ENVELOPE_VERSION,
        scope: DPAPI_SCOPE_TAG.to_owned(),
        ciphertext_b64: BASE64_STD.encode(&cipher),
    };
    let encoded = serde_json::to_vec_pretty(&envelope)
        .map_err(|e| format!("failed to encode encrypted session envelope: {e}"))?;

    atomic_write_bytes(path, &encoded)
        .map_err(|e| format!("failed finalizing encrypted session file: {e}"))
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
            && api_key.len() <= MAX_CREDENTIAL_BLOB_BYTES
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
