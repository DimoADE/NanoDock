//! Remote connection profile persistence, secret zeroization, and credential store abstractions.

use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::io;
use std::net::IpAddr;
use std::path::PathBuf;
use std::ptr;
use std::sync::Mutex;

use crate::fs_listing::{CompiledFilter, sort_entries};
use crate::model::{
    BrowseLocation, DirSnapshot, FileEntry, FilterSpec, RemoteConnectionProfile, RemoteProtocol,
    RemoteUri, SortSpec,
};

use super::RemoteFilesystem;
use super::ftp::FtpClient;
use super::sftp::SftpClient;
use super::webdav::WebDavClient;

/// Sensitive remote credential (password or passphrase) that zeroes its heap buffer on drop.
#[derive(Clone, PartialEq, Eq)]
pub struct RemoteSecret {
    bytes: Vec<u8>,
}

impl RemoteSecret {
    /// Creates a new secret from UTF-8 text.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self {
            bytes: value.into().into_bytes(),
        }
    }

    /// Exposes the secret as UTF-8 text for authentication headers or handshakes.
    #[must_use]
    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.bytes).unwrap_or_default()
    }

    /// Returns `true` when the secret is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }
}

impl fmt::Debug for RemoteSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RemoteSecret(***)")
    }
}

impl Drop for RemoteSecret {
    fn drop(&mut self) {
        for slot in &mut self.bytes {
            // SAFETY: `slot` is a valid, exclusively borrowed mutable reference inside `self.bytes`.
            unsafe {
                ptr::write_volatile(slot, 0);
            }
        }
        self.bytes.clear();
    }
}

/// Abstract credential backend decoupling `shell-files` from OS-specific vaults (e.g. DPAPI /
/// Windows Credential Manager in `shell-win32`).
pub trait RemoteCredentialStore: Send + Sync {
    /// Loads the stored secret for `profile_id`, if any.
    fn load_secret(&self, profile_id: &str) -> io::Result<Option<RemoteSecret>>;

    /// Stores or replaces the secret for `profile_id`.
    fn store_secret(&self, profile_id: &str, secret: &RemoteSecret) -> io::Result<()>;

    /// Deletes any stored secret for `profile_id`.
    fn delete_secret(&self, profile_id: &str) -> io::Result<()>;
}

/// Thread-safe in-memory credential store useful for session-only secrets and automated tests.
#[derive(Default)]
pub struct MemoryCredentialStore {
    secrets: Mutex<HashMap<String, RemoteSecret>>,
}

impl MemoryCredentialStore {
    /// Creates an empty in-memory credential store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl RemoteCredentialStore for MemoryCredentialStore {
    fn load_secret(&self, profile_id: &str) -> io::Result<Option<RemoteSecret>> {
        let guard = self
            .secrets
            .lock()
            .map_err(|_| io::Error::other("credential store lock poisoned"))?;
        Ok(guard.get(profile_id).cloned())
    }

    fn store_secret(&self, profile_id: &str, secret: &RemoteSecret) -> io::Result<()> {
        let mut guard = self
            .secrets
            .lock()
            .map_err(|_| io::Error::other("credential store lock poisoned"))?;
        guard.insert(profile_id.to_owned(), secret.clone());
        Ok(())
    }

    fn delete_secret(&self, profile_id: &str) -> io::Result<()> {
        let mut guard = self
            .secrets
            .lock()
            .map_err(|_| io::Error::other("credential store lock poisoned"))?;
        guard.remove(profile_id);
        Ok(())
    }
}

type LoadSecretFn = Box<dyn Fn(&str) -> io::Result<Option<RemoteSecret>> + Send + Sync>;
type StoreSecretFn = Box<dyn Fn(&str, &RemoteSecret) -> io::Result<()> + Send + Sync>;
type DeleteSecretFn = Box<dyn Fn(&str) -> io::Result<()> + Send + Sync>;

/// Closure-backed credential store adapter for plugging in host vaults such as
/// `shell_win32::foundation::WindowsCredentialVault`.
pub struct CallbackCredentialStore {
    on_load: LoadSecretFn,
    on_store: StoreSecretFn,
    on_delete: DeleteSecretFn,
}

impl CallbackCredentialStore {
    /// Constructs a callback-backed credential store.
    #[must_use]
    pub fn new(
        on_load: impl Fn(&str) -> io::Result<Option<RemoteSecret>> + Send + Sync + 'static,
        on_store: impl Fn(&str, &RemoteSecret) -> io::Result<()> + Send + Sync + 'static,
        on_delete: impl Fn(&str) -> io::Result<()> + Send + Sync + 'static,
    ) -> Self {
        Self {
            on_load: Box::new(on_load),
            on_store: Box::new(on_store),
            on_delete: Box::new(on_delete),
        }
    }
}

impl RemoteCredentialStore for CallbackCredentialStore {
    fn load_secret(&self, profile_id: &str) -> io::Result<Option<RemoteSecret>> {
        (self.on_load)(profile_id)
    }

    fn store_secret(&self, profile_id: &str, secret: &RemoteSecret) -> io::Result<()> {
        (self.on_store)(profile_id, secret)
    }

    fn delete_secret(&self, profile_id: &str) -> io::Result<()> {
        (self.on_delete)(profile_id)
    }
}

/// Persistent JSON store for saved [`RemoteConnectionProfile`] entries (never stores passwords).
#[derive(Debug, Clone)]
pub struct RemoteProfileStore {
    path: PathBuf,
    profiles: Vec<RemoteConnectionProfile>,
}

impl RemoteProfileStore {
    /// Loads connection profiles from `path` (or initializes an empty store if the file does not exist).
    pub fn load(path: PathBuf) -> io::Result<Self> {
        if !path.exists() {
            return Ok(Self {
                path,
                profiles: Vec::new(),
            });
        }
        let raw = fs::read_to_string(&path)?;
        let profiles: Vec<RemoteConnectionProfile> = if raw.trim().is_empty() {
            Vec::new()
        } else {
            serde_json::from_str(&raw).map_err(|err| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("invalid remote profile store JSON: {err}"),
                )
            })?
        };
        Ok(Self { path, profiles })
    }

    /// Creates an in-memory store bound to `path` without touching disk until [`Self::save`].
    #[must_use]
    pub fn empty(path: PathBuf) -> Self {
        Self {
            path,
            profiles: Vec::new(),
        }
    }

    /// Returns all configured connection profiles.
    #[must_use]
    pub fn profiles(&self) -> &[RemoteConnectionProfile] {
        &self.profiles
    }

    /// Finds a profile by its stable identifier.
    #[must_use]
    pub fn find(&self, id: &str) -> Option<&RemoteConnectionProfile> {
        self.profiles.iter().find(|p| p.id == id)
    }

    /// Inserts or updates a profile by `profile.id` and atomically persists the store.
    pub fn upsert(&mut self, profile: RemoteConnectionProfile) -> io::Result<()> {
        if let Some(existing) = self.profiles.iter_mut().find(|p| p.id == profile.id) {
            *existing = profile;
        } else {
            self.profiles.push(profile);
        }
        self.save()
    }

    /// Removes a profile by `id` and persists the store, returning `true` if one was removed.
    pub fn remove(&mut self, id: &str) -> io::Result<bool> {
        let before = self.profiles.len();
        self.profiles.retain(|p| p.id != id);
        if self.profiles.len() == before {
            return Ok(false);
        }
        self.save()?;
        Ok(true)
    }

    /// Atomically writes the profile list to disk via a sibling temporary file.
    pub fn save(&self) -> io::Result<()> {
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let payload = serde_json::to_string_pretty(&self.profiles).map_err(|err| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("failed to serialize remote profiles: {err}"),
            )
        })?;
        let tmp_path = self.path.with_extension("json.tmp");
        fs::write(&tmp_path, payload)?;
        if fs::rename(&tmp_path, &self.path).is_err() {
            if self.path.exists() {
                fs::remove_file(&self.path)?;
            }
            fs::rename(&tmp_path, &self.path)?;
        }
        Ok(())
    }
}

/// Returns `true` when `host` identifies the local loopback interface (`localhost`, `127.x.x.x`, `::1`).
#[must_use]
pub fn is_loopback_host(host: &str) -> bool {
    let trimmed = host.trim().trim_start_matches('[').trim_end_matches(']');
    if trimmed.eq_ignore_ascii_case("localhost") {
        return true;
    }
    trimmed.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// Enforces transport security: rejects non-loopback plaintext connections unless the profile
/// explicitly opts into `allow_insecure_plaintext`.
pub fn ensure_transport_security(
    profile: &RemoteConnectionProfile,
    encrypted: bool,
) -> io::Result<()> {
    if encrypted || profile.allow_insecure_plaintext || is_loopback_host(&profile.host) {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!(
            "refused plaintext {} connection to non-loopback host '{}'; enable TLS or allow_insecure_plaintext explicitly",
            profile.protocol.scheme(),
            profile.host
        ),
    ))
}

/// Constructs a normalized [`FileEntry`] representing a child item inside a remote directory.
#[must_use]
pub fn remote_file_entry(
    parent_uri: &RemoteUri,
    name: String,
    is_dir: bool,
    size_bytes: Option<u64>,
    modified_unix_secs: i64,
) -> FileEntry {
    let child_uri = parent_uri.join_child(&name);
    let is_hidden = name.starts_with('.');
    let mut entry = FileEntry::new(
        PathBuf::from(child_uri.display_uri()),
        name,
        is_dir,
        false,
        size_bytes,
        modified_unix_secs,
        modified_unix_secs,
        is_hidden,
        false,
        false,
    );
    entry.id = child_uri.display_uri();
    entry
}

/// Lists a remote directory via the appropriate protocol client and returns a sorted/filtered
/// [`DirSnapshot`].
pub fn list_remote_snapshot(
    uri: &RemoteUri,
    profile: &RemoteConnectionProfile,
    credentials: &dyn RemoteCredentialStore,
    sort: SortSpec,
    filter: &FilterSpec,
    generation: u64,
) -> io::Result<DirSnapshot> {
    let raw_entries = match profile.protocol {
        RemoteProtocol::WebDav => WebDavClient::new().list_dir(uri, profile, credentials)?,
        RemoteProtocol::Ftp | RemoteProtocol::Ftps => {
            FtpClient::new().list_dir(uri, profile, credentials)?
        }
        RemoteProtocol::Sftp => SftpClient::new().list_dir(uri, profile, credentials)?,
    };

    let compiled = CompiledFilter::new(filter);
    let mut entries: Vec<FileEntry> = raw_entries
        .into_iter()
        .filter(|entry| compiled.matches_entry(entry))
        .collect();
    sort_entries(&mut entries, sort);

    let total_size_bytes = entries.iter().filter_map(|e| e.size_bytes).sum();
    let total_count = entries.len();
    Ok(DirSnapshot {
        generation,
        location: BrowseLocation::Remote(uri.clone()),
        entries,
        total_count,
        total_size_bytes,
        is_network_path: true,
        truncated: false,
        is_partial: false,
        is_similar_fallback: false,
    })
}
