//! Named Pipe SDDL security descriptor construction and RAII handle helpers.
//!
//! Enforces strict local-only ACL (`PIPE_SDDL`) and `PIPE_REJECT_REMOTE_CLIENTS` on every
//! pipe instance created by `nanosearch-svc`.

use std::io;
use std::mem::size_of;

use shell_search::ipc::PIPE_SDDL;
use windows::Win32::Foundation::{
    CloseHandle, FALSE, HANDLE, HLOCAL, INVALID_HANDLE_VALUE, LocalFree,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX,
};
use windows::Win32::System::Pipes::{
    CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::System::Threading::{CreateEventW, ResetEvent, SetEvent};
use windows::core::PCWSTR;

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
