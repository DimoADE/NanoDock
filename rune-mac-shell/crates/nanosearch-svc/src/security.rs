//! Named Pipe SDDL security descriptor construction, client SID authentication, and RAII handle helpers.
//!
//! Enforces strict local-only ACL (`PIPE_SDDL`), `PIPE_REJECT_REMOTE_CLIENTS`, and per-client
//! `ImpersonateNamedPipeClient` + `GetTokenInformation(TokenUser)` SID verification on every pipe
//! session accepted by `nanosearch-svc`.

use std::ffi::c_void;
use std::io;
use std::mem::size_of;

use shell_search::ipc::PIPE_SDDL;
use windows::Win32::Foundation::{
    CloseHandle, FALSE, HANDLE, HLOCAL, INVALID_HANDLE_VALUE, LocalFree,
};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    GetTokenInformation, IsWellKnownSid, LookupAccountSidW, PSECURITY_DESCRIPTOR, PSID,
    RevertToSelf, SECURITY_ATTRIBUTES, SID_NAME_USE, TOKEN_ELEVATION, TOKEN_QUERY, TOKEN_USER,
    TokenElevation, TokenUser, WinAnonymousSid, WinBuiltinAdministratorsSid, WinBuiltinGuestsSid,
    WinLocalSystemSid, WinNullSid,
};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX,
};
use windows::Win32::System::Pipes::{
    CreateNamedPipeW, GetNamedPipeClientProcessId, ImpersonateNamedPipeClient, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentThread, OpenThreadToken, ResetEvent, SetEvent,
};
use windows::core::{PCWSTR, PWSTR};

/// Maximum concurrent client instances allowed on the Named Pipe.
pub const MAX_PIPE_INSTANCES: u32 = 16;

/// Outbound pipe buffer size (256 KiB) for high-throughput MFT record chunks.
pub const PIPE_OUT_BUFFER_BYTES: u32 = 256 * 1024;

/// Inbound pipe buffer size (64 KiB) for compact client commands.
pub const PIPE_IN_BUFFER_BYTES: u32 = 64 * 1024;

/// Default pipe wait timeout in milliseconds.
pub const PIPE_DEFAULT_TIMEOUT_MS: u32 = 1_000;

/// RAII wrapper around a Win32 `HANDLE` that closes it automatically on drop.
pub struct OwnedHandle(HANDLE);

// SAFETY: Win32 kernel handles (pipes, events) are process-global and safe to share/send.
unsafe impl Send for OwnedHandle {}
// SAFETY: Shared read-only access to the raw handle value is safe; Win32 handles are kernel-synchronized.
unsafe impl Sync for OwnedHandle {}

impl OwnedHandle {
    /// Wraps a raw handle, failing if it is null or `INVALID_HANDLE_VALUE`.
    pub fn new(handle: HANDLE) -> io::Result<Self> {
        if handle.is_invalid() || handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(handle))
    }

    /// Returns the underlying raw Win32 `HANDLE`.
    #[inline]
    pub fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() && self.0 != INVALID_HANDLE_VALUE {
            // SAFETY: Handle is exclusively owned by this RAII guard (or shared via `Arc<OwnedHandle>`).
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

/// RAII wrapper around a heap-allocated Win32 `SECURITY_DESCRIPTOR` parsed from SDDL.
pub struct PipeSecurityDescriptor {
    sd: PSECURITY_DESCRIPTOR,
    #[cfg(test)]
    byte_len: u32,
}

// SAFETY: The underlying self-relative `SECURITY_DESCRIPTOR` buffer is immutable after creation.
unsafe impl Send for PipeSecurityDescriptor {}
// SAFETY: Immutable read-only access across threads is safe.
unsafe impl Sync for PipeSecurityDescriptor {}

impl PipeSecurityDescriptor {
    /// Builds the default NanoSearch pipe ACL using the frozen [`PIPE_SDDL`] contract:
    /// `LocalSystem` (GA), `Administrators` (GA), and local interactive users `IU` (GRGW).
    pub fn default_pipe_acl() -> io::Result<Self> {
        if !sddl_enforces_local_interactive_only(PIPE_SDDL) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "pipe SDDL violates local-only privacy policy",
            ));
        }
        Self::from_sddl(PIPE_SDDL)
    }

    /// Parses an SDDL string via `ConvertStringSecurityDescriptorToSecurityDescriptorW`.
    pub fn from_sddl(sddl: &str) -> io::Result<Self> {
        let wide = encode_wide(sddl);
        let mut sd = PSECURITY_DESCRIPTOR::default();
        let mut byte_len = 0u32;
        // SAFETY: `wide` is NUL-terminated UTF-16; returned buffer is freed via `LocalFree` in `Drop`.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(wide.as_ptr()),
                SDDL_REVISION_1,
                &mut sd,
                Some(&mut byte_len),
            )
        }
        .map_err(|e| io::Error::from_raw_os_error(e.code().0))?;

        if sd.0.is_null() || byte_len == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "empty security descriptor returned from SDDL",
            ));
        }
        Ok(Self {
            sd,
            #[cfg(test)]
            byte_len,
        })
    }

    /// Returns a `SECURITY_ATTRIBUTES` pointing to this descriptor (valid for `&self`'s lifetime).
    pub fn as_security_attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.sd.0,
            bInheritHandle: FALSE,
        }
    }

    /// Returns the size in bytes of the parsed binary `SECURITY_DESCRIPTOR`.
    #[cfg(test)]
    #[inline]
    pub fn byte_len(&self) -> u32 {
        self.byte_len
    }
}

impl Drop for PipeSecurityDescriptor {
    fn drop(&mut self) {
        if !self.sd.0.is_null() {
            // SAFETY: Allocated by `ConvertStringSecurityDescriptorToSecurityDescriptorW` on LocalAlloc heap.
            let _ = unsafe { LocalFree(Some(HLOCAL(self.sd.0))) };
            self.sd = PSECURITY_DESCRIPTOR::default();
        }
    }
}

/// Creates a hardened local-only Named Pipe server instance with `PIPE_REJECT_REMOTE_CLIENTS`
/// and the supplied SDDL security descriptor.
pub fn create_secure_pipe_instance(
    pipe_name: &str,
    security: &PipeSecurityDescriptor,
    first_instance: bool,
) -> io::Result<OwnedHandle> {
    let wide_name = encode_wide(pipe_name);
    let mut open_mode = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
    if first_instance {
        open_mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    let pipe_mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
    let sa = security.as_security_attributes();

    // SAFETY: `wide_name` is NUL-terminated UTF-16 and `sa` points to a live `SECURITY_DESCRIPTOR`.
    let handle = unsafe {
        CreateNamedPipeW(
            PCWSTR(wide_name.as_ptr()),
            open_mode,
            pipe_mode,
            MAX_PIPE_INSTANCES,
            PIPE_OUT_BUFFER_BYTES,
            PIPE_IN_BUFFER_BYTES,
            PIPE_DEFAULT_TIMEOUT_MS,
            Some(&sa),
        )
    };
    OwnedHandle::new(handle)
}

/// Creates an unnamed manual-reset Win32 event initially in the non-signaled state.
pub fn create_manual_reset_event() -> io::Result<OwnedHandle> {
    // SAFETY: Creates a fresh local event handle owned by the returned `OwnedHandle`.
    let handle = unsafe { CreateEventW(None, true, false, PCWSTR::null()) }
        .map_err(|e| io::Error::from_raw_os_error(e.code().0))?;
    OwnedHandle::new(handle)
}

/// Signals a manual-reset Win32 event.
pub fn signal_event(event: HANDLE) {
    // SAFETY: Caller supplies a valid event handle.
    let _ = unsafe { SetEvent(event) };
}

/// Resets a manual-reset Win32 event to non-signaled.
pub fn reset_event(event: HANDLE) -> io::Result<()> {
    // SAFETY: Caller supplies a valid event handle.
    unsafe { ResetEvent(event) }.map_err(|e| io::Error::from_raw_os_error(e.code().0))
}

/// Encodes a Rust `&str` as NUL-terminated UTF-16.
pub fn encode_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Verified security identity of a connected local Named Pipe client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PipeClientIdentity {
    pub sid: String,
    pub client_pid: u32,
    pub is_system_or_admin: bool,
    pub account_name: Option<String>,
    pub allowed_user_profile_prefix: Option<String>,
}

impl PipeClientIdentity {
    /// Returns `true` when this client runs as `LocalSystem` or an elevated Administrator.
    #[inline]
    pub fn is_elevated_or_system(&self) -> bool {
        self.is_system_or_admin
    }

    /// Returns the lowercase `c:\users\<account>` profile directory prefix allowed for a standard
    /// non-elevated interactive client, or `None` for elevated/SYSTEM clients (unrestricted).
    #[inline]
    pub fn allowed_profile_prefix(&self) -> Option<&str> {
        if self.is_elevated_or_system() {
            None
        } else {
            self.allowed_user_profile_prefix.as_deref()
        }
    }

    /// Returns `true` when this client is permitted to access resources owned by `owner_sid`
    /// (same user SID, or `LocalSystem`/elevated Administrator).
    #[inline]
    pub fn allows_owner_sid(&self, owner_sid: &str) -> bool {
        self.is_system_or_admin || is_same_user_sid(&self.sid, owner_sid)
    }
}

/// Computes the canonical lowercase `c:\users\<account>` profile prefix for an account name.
pub fn user_profile_prefix_for_account(account_name: &str) -> Option<String> {
    let trimmed = account_name.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(format!("c:\\users\\{}", trimmed.to_ascii_lowercase()))
}

/// Returns `true` when a direct child directory name under `C:\Users` is visible to `client`:
/// elevated/SYSTEM clients see all profiles; standard users see their own profile plus shared
/// system folders (`Public`, `Default`, `Default User`, `All Users`) while other users are isolated.
pub fn is_users_child_allowed_for_client(
    client: &PipeClientIdentity,
    users_child_name: &str,
) -> bool {
    if client.is_elevated_or_system() {
        return true;
    }
    let lower = users_child_name.trim().to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "public" | "default" | "default user" | "all users"
    ) {
        return true;
    }
    let Some(allowed_prefix) = client.allowed_profile_prefix() else {
        return false;
    };
    let allowed_user = allowed_prefix
        .strip_prefix("c:\\users\\")
        .unwrap_or(allowed_prefix);
    lower == allowed_user
}

/// Enforces `C:\Users\<OtherUser>\` path isolation for non-elevated interactive clients.
pub fn is_path_allowed_for_client(client: &PipeClientIdentity, path: &str) -> bool {
    if client.is_elevated_or_system() {
        return true;
    }
    let norm = path.replace('/', "\\").to_ascii_lowercase();
    let trimmed = norm.strip_prefix(r"\\?\").unwrap_or(&norm);
    let Some(after_users) = trimmed.strip_prefix("c:\\users\\") else {
        return true;
    };
    let first_seg = after_users.split('\\').next().unwrap_or("");
    if first_seg.is_empty() {
        return true;
    }
    is_users_child_allowed_for_client(client, first_seg)
}

struct ImpersonationGuard;

impl Drop for ImpersonationGuard {
    fn drop(&mut self) {
        // SAFETY: Always reverts the thread impersonation token established by `ImpersonateNamedPipeClient`.
        let _ = unsafe { RevertToSelf() };
    }
}

/// Verifies that an SDDL DACL never grants access to Everyone (`WD`), Anonymous (`AN`),
/// Network (`NU`), or Built-in Guests (`BG`).
pub fn sddl_enforces_local_interactive_only(sddl: &str) -> bool {
    let upper = sddl.to_ascii_uppercase();
    upper.starts_with("D:")
        && !upper.contains(";;;WD)")
        && !upper.contains(";;;AN)")
        && !upper.contains(";;;NU)")
        && !upper.contains(";;;BG)")
}

/// Authenticates a connected Named Pipe client via `ImpersonateNamedPipeClient`,
/// `OpenThreadToken`, `GetTokenInformation(TokenUser)`, and `GetNamedPipeClientProcessId`.
///
/// Must be called after at least one byte has been read from `pipe` so Windows has established
/// the client's security context. Rejects anonymous, null, guest, and non-local/invalid SIDs.
pub fn authenticate_pipe_client(pipe: HANDLE) -> io::Result<PipeClientIdentity> {
    let mut client_pid = 0u32;
    // SAFETY: `pipe` is a valid connected Named Pipe server handle.
    unsafe { GetNamedPipeClientProcessId(pipe, &mut client_pid) }
        .map_err(|e| io::Error::from_raw_os_error(e.code().0))?;
    if client_pid == 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "pipe client has invalid PID 0",
        ));
    }

    // SAFETY: Establishes identification-level impersonation; `_revert` guarantees `RevertToSelf`.
    unsafe { ImpersonateNamedPipeClient(pipe) }
        .map_err(|e| io::Error::from_raw_os_error(e.code().0))?;
    let _revert = ImpersonationGuard;

    let mut raw_token = HANDLE::default();
    // SAFETY: `open_as_self = true` works under `SECURITY_IDENTIFICATION` impersonation level.
    unsafe { OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, true, &mut raw_token) }
        .map_err(|e| io::Error::from_raw_os_error(e.code().0))?;
    let token = OwnedHandle::new(raw_token)?;

    let (sid, is_system_or_admin, account_name) = extract_token_user_sid(token.raw())?;
    drop(token);
    drop(_revert);

    if !is_authorized_client_sid(&sid) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("unauthorized pipe client SID: {sid}"),
        ));
    }
    let allowed_user_profile_prefix = if is_system_or_admin {
        None
    } else {
        account_name
            .as_deref()
            .and_then(user_profile_prefix_for_account)
    };
    Ok(PipeClientIdentity {
        sid,
        client_pid,
        is_system_or_admin,
        account_name,
        allowed_user_profile_prefix,
    })
}

fn lookup_account_name(sid: PSID) -> Option<String> {
    let mut name_len = 0u32;
    let mut domain_len = 0u32;
    let mut sid_use = SID_NAME_USE::default();
    // SAFETY: First call probes required UTF-16 buffer lengths for `sid`.
    let _ = unsafe {
        LookupAccountSidW(
            PCWSTR::null(),
            sid,
            None,
            &mut name_len,
            None,
            &mut domain_len,
            &mut sid_use,
        )
    };
    if name_len == 0 || name_len > 1024 {
        return None;
    }
    let mut name_buf = vec![0u16; name_len as usize];
    let mut domain_buf = vec![0u16; domain_len.max(1) as usize];
    // SAFETY: Buffers are allocated to the lengths reported by `LookupAccountSidW`.
    unsafe {
        LookupAccountSidW(
            PCWSTR::null(),
            sid,
            Some(PWSTR(name_buf.as_mut_ptr())),
            &mut name_len,
            Some(PWSTR(domain_buf.as_mut_ptr())),
            &mut domain_len,
            &mut sid_use,
        )
    }
    .ok()?;
    let actual_len = (name_len as usize).min(name_buf.len());
    let name = String::from_utf16_lossy(&name_buf[..actual_len])
        .trim_end_matches('\0')
        .trim()
        .to_string();
    (!name.is_empty()).then_some(name)
}

fn extract_token_user_sid(token: HANDLE) -> io::Result<(String, bool, Option<String>)> {
    let mut needed = 0u32;
    // SAFETY: First call probes the required buffer size for `TokenUser`.
    let _ = unsafe { GetTokenInformation(token, TokenUser, None, 0, &mut needed) };
    let needed_len = needed as usize;
    if needed_len < size_of::<TOKEN_USER>() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "failed to query client TokenUser length",
        ));
    }

    let mut aligned_buf = vec![0u64; needed_len.div_ceil(size_of::<u64>())];
    // SAFETY: `aligned_buf` is 8-byte aligned and at least `needed` bytes long.
    unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            Some(aligned_buf.as_mut_ptr().cast::<c_void>()),
            needed,
            &mut needed,
        )
    }
    .map_err(|e| io::Error::from_raw_os_error(e.code().0))?;

    // SAFETY: Buffer starts with a valid kernel-populated `TOKEN_USER` struct.
    let user_sid = unsafe { (*(aligned_buf.as_ptr().cast::<TOKEN_USER>())).User.Sid };
    let is_forbidden_well_known = unsafe {
        IsWellKnownSid(user_sid, WinAnonymousSid).as_bool()
            || IsWellKnownSid(user_sid, WinNullSid).as_bool()
            || IsWellKnownSid(user_sid, WinBuiltinGuestsSid).as_bool()
    };
    if is_forbidden_well_known {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "rejected anonymous, null, or guest pipe client",
        ));
    }

    let is_well_known_priv = unsafe {
        IsWellKnownSid(user_sid, WinLocalSystemSid).as_bool()
            || IsWellKnownSid(user_sid, WinBuiltinAdministratorsSid).as_bool()
    };
    let mut elevation = TOKEN_ELEVATION::default();
    let mut elev_len = 0u32;
    let is_elevated = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            Some((&mut elevation as *mut TOKEN_ELEVATION).cast::<c_void>()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut elev_len,
        )
    }
    .is_ok()
        && elevation.TokenIsElevated != 0;

    let mut sid_ptr = PWSTR::null();
    // SAFETY: `user_sid` points inside `aligned_buf`; returned string is freed via `LocalFree`.
    unsafe { ConvertSidToStringSidW(user_sid, &mut sid_ptr) }
        .map_err(|e| io::Error::from_raw_os_error(e.code().0))?;
    let sid_res = unsafe { sid_ptr.to_string() }.map_err(|_| {
        io::Error::new(io::ErrorKind::InvalidData, "invalid UTF-16 client SID")
    });
    // SAFETY: `sid_ptr` was allocated on the LocalAlloc heap by `ConvertSidToStringSidW`.
    let _ = unsafe { LocalFree(Some(HLOCAL(sid_ptr.0.cast()))) };
    let sid = sid_res?;
    let account_name = lookup_account_name(user_sid);

    Ok((sid, is_well_known_priv || is_elevated, account_name))
}

/// Validates that a canonical Windows SID string represents an authorized local/domain user,
/// Microsoft/Azure AD account, `LocalSystem`, or `Administrators` (rejecting Anonymous, Null,
/// Everyone, Network, and Guest SIDs).
pub fn is_authorized_client_sid(sid: &str) -> bool {
    let trimmed = sid.trim();
    if !is_valid_sid_syntax(trimmed) {
        return false;
    }
    if matches!(
        trimmed,
        "S-1-0-0" | "S-1-1-0" | "S-1-5-2" | "S-1-5-7" | "S-1-5-32-546"
    ) {
        return false;
    }
    if matches!(trimmed, "S-1-5-18" | "S-1-5-32-544") {
        return true;
    }
    if let Some(rest) = trimmed.strip_prefix("S-1-5-21-") {
        let mut parts = rest.split('-');
        let mut count = 0usize;
        let mut last = "";
        for p in &mut parts {
            count += 1;
            last = p;
        }
        // Standard local/domain SIDs have 3 domain sub-authorities + 1 RID (4+ parts).
        // Explicitly reject domain Guest account (RID 501).
        return count >= 4 && last != "501";
    }
    if let Some(rest) = trimmed.strip_prefix("S-1-12-1-") {
        // Azure AD / Entra ID / Microsoft Account user SIDs on Windows 10/11.
        return rest.split('-').count() >= 4;
    }
    false
}

/// Returns `true` when two canonical SID strings represent the exact same security principal.
pub fn is_same_user_sid(owner_sid: &str, client_sid: &str) -> bool {
    let a = owner_sid.trim();
    let b = client_sid.trim();
    is_valid_sid_syntax(a) && is_valid_sid_syntax(b) && a.eq_ignore_ascii_case(b)
}

/// Enforces cross-user privacy isolation: rejects access to resources owned by another user's SID
/// unless the client owns the resource or holds `LocalSystem`/Administrator privilege.
pub fn verify_user_profile_isolation(
    client: &PipeClientIdentity,
    target_owner_sid: &str,
) -> io::Result<()> {
    if client.allows_owner_sid(target_owner_sid) {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "cross-user privacy isolation denied client SID {} access to owner SID {}",
                client.sid, target_owner_sid
            ),
        ))
    }
}

fn is_valid_sid_syntax(sid: &str) -> bool {
    let Some(rest) = sid.strip_prefix("S-1-") else {
        return false;
    };
    !rest.is_empty()
        && rest
            .split('-')
            .all(|seg| !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod sid_isolation_tests {
    use super::*;

    #[test]
    fn authorized_sid_policy_accepts_users_and_rejects_low_trust_principals() {
        assert!(is_authorized_client_sid("S-1-5-18"));
        assert!(is_authorized_client_sid("S-1-5-32-544"));
        assert!(is_authorized_client_sid(
            "S-1-5-21-3623811015-3361044348-30300820-1001"
        ));
        assert!(is_authorized_client_sid(
            "S-1-12-1-1234567890-1234567890-1234567890-1234567890"
        ));

        for denied in [
            "",
            "NOT-A-SID",
            "S-1-0-0",
            "S-1-1-0",
            "S-1-5-2",
            "S-1-5-7",
            "S-1-5-32-546",
            "S-1-5-21-3623811015-3361044348-30300820-501",
        ] {
            assert!(!is_authorized_client_sid(denied), "must deny {denied:?}");
        }
    }

    #[test]
    fn cross_user_profile_isolation_blocks_other_user_sids() {
        let user_a = PipeClientIdentity {
            sid: "S-1-5-21-100-200-300-1001".to_string(),
            client_pid: 4242,
            is_system_or_admin: false,
            account_name: Some("Alice".to_string()),
            allowed_user_profile_prefix: user_profile_prefix_for_account("Alice"),
        };
        let user_b_sid = "S-1-5-21-100-200-300-1002";
        assert!(!user_a.is_elevated_or_system());
        assert_eq!(user_a.allowed_profile_prefix(), Some("c:\\users\\alice"));
        assert!(verify_user_profile_isolation(&user_a, &user_a.sid).is_ok());
        let err = verify_user_profile_isolation(&user_a, user_b_sid).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);

        assert!(is_users_child_allowed_for_client(&user_a, "Alice"));
        assert!(is_users_child_allowed_for_client(&user_a, "Public"));
        assert!(!is_users_child_allowed_for_client(&user_a, "Bob"));
        assert!(is_path_allowed_for_client(&user_a, r"C:\Users\Alice\Documents\a.txt"));
        assert!(is_path_allowed_for_client(&user_a, r"C:\Users\Public\shared.txt"));
        assert!(is_path_allowed_for_client(&user_a, r"C:\Projects\repo\main.rs"));
        assert!(!is_path_allowed_for_client(&user_a, r"C:\Users\Bob\Documents\secret.docx"));

        let admin = PipeClientIdentity {
            sid: "S-1-5-18".to_string(),
            client_pid: 100,
            is_system_or_admin: true,
            account_name: Some("SYSTEM".to_string()),
            allowed_user_profile_prefix: None,
        };
        assert!(admin.is_elevated_or_system());
        assert_eq!(admin.allowed_profile_prefix(), None);
        assert!(verify_user_profile_isolation(&admin, user_b_sid).is_ok());
        assert!(is_users_child_allowed_for_client(&admin, "Bob"));
        assert!(is_path_allowed_for_client(&admin, r"C:\Users\Bob\Documents\secret.docx"));
    }

    #[test]
    fn pipe_sddl_policy_rejects_world_anonymous_network_and_guests() {
        assert!(sddl_enforces_local_interactive_only(PIPE_SDDL));
        assert!(!sddl_enforces_local_interactive_only("D:(A;;GRGW;;;WD)"));
        assert!(!sddl_enforces_local_interactive_only("D:(A;;GRGW;;;AN)"));
        assert!(!sddl_enforces_local_interactive_only("D:(A;;GRGW;;;NU)"));
        assert!(!sddl_enforces_local_interactive_only("D:(A;;GRGW;;;BG)"));
    }
}
