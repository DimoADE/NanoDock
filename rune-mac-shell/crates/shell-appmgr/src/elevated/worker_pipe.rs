//! UAC elevated worker subprocess isolation over a local, ACL-hardened Named Pipe.
//!
//! Spawns / accepts a short-lived `<exe> --elevated-worker --pipe <id>` process that:
//! 1. Validates `<id>` strictly against path/pipe injection (`[A-Za-z0-9_-]{8,64}`);
//! 2. Reads the one-time 256-bit hex session token and parent PID from environment variables;
//! 3. Verifies via `shell_win32::OwnedHandle::open_process` + `QueryFullProcessImageNameW` that
//!    the parent PID exists and runs the exact same canonical executable image;
//! 4. Connects to `\\.\pipe\NanoDockElevatedWorker_<id>` with `SECURITY_IDENTIFICATION` QoS,
//!    verifies `GetNamedPipeServerProcessId == expected_parent_pid`, reads one bounded frame
//!    (`<= 512 KiB`), checks the session token in constant time, validates and executes the single
//!    `ElevatedOpRequest`, writes back one bounded `ElevatedOpResult`, and exits immediately.

use std::collections::hash_map::RandomState;
use std::ffi::OsString;
use std::hash::{BuildHasher, Hasher};
use std::mem::size_of;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use shell_win32::OwnedHandle;
use windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GENERIC_READ, GENERIC_WRITE,
    HANDLE,
};
use windows::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACL, ACL_REVISION, AddAccessAllowedAce, CreateWellKnownSid, GetLengthSid,
    GetTokenInformation, InitializeAcl, InitializeSecurityDescriptor, PSECURITY_DESCRIPTOR, PSID,
    SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR, SetSecurityDescriptorDacl, TOKEN_USER, TokenUser,
    WinBuiltinAdministratorsSid,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_SHARE_NONE, FlushFileBuffers, OPEN_EXISTING,
    PIPE_ACCESS_DUPLEX, ReadFile, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT, WriteFile,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeServerProcessId,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT, WaitNamedPipeW,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::core::{PCWSTR, PWSTR};

use crate::elevated::dispatch::{execute_elevated_op, run_elevated_helper_files};
use crate::elevated::protocol::{ELEVATED_CLI_FLAG, validate_elevated_request};
use crate::model::{AppMgrError, AppMgrResult, ElevatedOpRequest, ElevatedOpResult};

/// CLI flag identifying an isolated UAC elevated worker subprocess.
pub const ELEVATED_WORKER_FLAG: &str = "--elevated-worker";
/// CLI flag specifying the one-time local Named Pipe identifier.
pub const ELEVATED_PIPE_FLAG: &str = "--pipe";
/// Environment variable carrying the 64-hex (256-bit) one-time session token.
pub const ELEVATED_TOKEN_ENV: &str = "NANODOCK_ELEVATED_WORKER_TOKEN";
/// Environment variable carrying the expected parent process ID.
pub const ELEVATED_PARENT_PID_ENV: &str = "NANODOCK_ELEVATED_PARENT_PID";
/// Maximum serialized JSON payload accepted over the elevated worker Named Pipe (512 KiB).
pub const MAX_WORKER_PIPE_MESSAGE_BYTES: usize = 512 * 1024;

const WORKER_PIPE_PREFIX: &str = r"\\.\pipe\NanoDockElevatedWorker_";
const PIPE_ID_MIN_LEN: usize = 8;
const PIPE_ID_MAX_LEN: usize = 64;
const SESSION_TOKEN_HEX_LEN: usize = 64;
const PIPE_BUFFER_BYTES: u32 = 64 * 1024;
const CLIENT_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const SECURITY_DESCRIPTOR_REVISION_1: u32 = 1;

static ENTROPY_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Authenticated single-shot envelope sent from the parent process to the elevated worker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkerPipeEnvelope {
    pub token: String,
    pub parent_pid: u32,
    pub request: ElevatedOpRequest,
}

/// Validates that `id` is a safe pipe identifier (`[A-Za-z0-9_-]{8,64}`).
///
/// Rejects path separators, `..`, whitespace, control characters, empty strings, and oversized IDs
/// to prevent Named Pipe name injection or path traversal.
pub fn validate_pipe_id(id: &str) -> AppMgrResult<()> {
    if !(PIPE_ID_MIN_LEN..=PIPE_ID_MAX_LEN).contains(&id.len()) {
        return Err(AppMgrError::InvalidInput(format!(
            "elevated pipe id length must be in {PIPE_ID_MIN_LEN}..={PIPE_ID_MAX_LEN}"
        )));
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(AppMgrError::InvalidInput(
            "elevated pipe id contains forbidden characters".into(),
        ));
    }
    Ok(())
}

/// Formats the canonical Windows Named Pipe path `\\.\pipe\NanoDockElevatedWorker_<id>`.
pub fn elevated_pipe_name(id: &str) -> AppMgrResult<String> {
    validate_pipe_id(id)?;
    Ok(format!("{WORKER_PIPE_PREFIX}{id}"))
}

/// Validates that `token` is a 64-character ASCII hexadecimal (256-bit) one-time session token.
pub fn validate_session_token(token: &str) -> AppMgrResult<()> {
    if token.len() != SESSION_TOKEN_HEX_LEN || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(AppMgrError::InvalidInput(
            "elevated worker token must be 64 hexadecimal characters".into(),
        ));
    }
    Ok(())
}

/// Constant-time byte slice equality check for one-time authentication tokens.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&lhs, &rhs) in a.iter().zip(b.iter()) {
        diff |= lhs ^ rhs;
    }
    std::hint::black_box(diff) == 0
}

/// Generates a 256-bit (64 lowercase hex char) one-time session token backed by OS CSPRNG entropy.
///
/// Each 64-bit lane instantiates a fresh `std::collections::hash_map::RandomState` (which draws
/// fresh 128-bit keys from Windows `BCryptGenRandom` inside `std`) mixed with process ID, wall
/// time, and a monotonic atomic counter.
pub fn generate_worker_session_token() -> String {
    let words = sample_entropy_words(0x544F_4B45_4E5F_3235, 4);
    format!(
        "{:016x}{:016x}{:016x}{:016x}",
        words[0], words[1], words[2], words[3]
    )
}

/// Generates a 128-bit (32 lowercase hex char) pipe identifier satisfying [`validate_pipe_id`].
pub fn generate_worker_pipe_id() -> String {
    let words = sample_entropy_words(0x5049_5045_5F49_4431, 2);
    format!("{:016x}{:016x}", words[0], words[1])
}

fn sample_entropy_words(domain: u64, count: usize) -> Vec<u64> {
    let pid = u64::from(std::process::id());
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0u128, |d| d.as_nanos());
    let mut out = Vec::with_capacity(count);
    for lane in 0..count {
        let seq = ENTROPY_COUNTER.fetch_add(1, Ordering::Relaxed);
        let state = RandomState::new();
        let mut hasher = state.build_hasher();
        hasher.write_u64(domain);
        hasher.write_usize(lane);
        hasher.write_u64(pid);
        hasher.write_u64(seq);
        hasher.write_u128(nanos);
        out.push(hasher.finish());
    }
    out
}

/// Formats CLI arguments (`--elevated-worker --pipe <id>`) after validating `pipe_id`.
pub fn format_elevated_worker_args(pipe_id: &str) -> AppMgrResult<String> {
    validate_pipe_id(pipe_id)?;
    Ok(format!("{ELEVATED_WORKER_FLAG} {ELEVATED_PIPE_FLAG} {pipe_id}"))
}

/// Parses `--elevated-worker --pipe <id>` or `--elevated-worker --pipe=<id>` from raw CLI args.
///
/// Accepts either flag order, rejects missing values, duplicate flags, or unexpected extra tokens.
pub fn parse_elevated_worker_args(args: &[String]) -> Option<String> {
    let mut has_worker_flag = false;
    let mut pipe_id: Option<String> = None;
    let mut idx = 0usize;
    while idx < args.len() {
        let arg = args[idx].as_str();
        if arg == ELEVATED_WORKER_FLAG {
            if has_worker_flag {
                return None;
            }
            has_worker_flag = true;
            idx += 1;
        } else if arg == ELEVATED_PIPE_FLAG {
            if pipe_id.is_some() {
                return None;
            }
            let val = args.get(idx + 1)?;
            if val.is_empty() || val.starts_with("--") {
                return None;
            }
            pipe_id = Some(val.clone());
            idx += 2;
        } else {
            let val = arg.strip_prefix("--pipe=")?;
            if pipe_id.is_some() || val.is_empty() || val.starts_with("--") {
                return None;
            }
            pipe_id = Some(val.to_owned());
            idx += 1;
        }
    }
    if has_worker_flag { pipe_id } else { None }
}

/// Verifies that `expected_parent_pid` refers to a live process whose canonical executable image
/// matches `expected_exe`, preventing arbitrary processes from invoking the elevated worker.
pub fn verify_parent_process(expected_parent_pid: u32, expected_exe: &Path) -> AppMgrResult<()> {
    if expected_parent_pid == 0 || expected_parent_pid == 4 {
        return Err(AppMgrError::InvalidInput(format!(
            "invalid elevated parent PID: {expected_parent_pid}"
        )));
    }
    let expected_key = canonical_exe_key(expected_exe)?;
    let proc_handle = OwnedHandle::open_process(
        PROCESS_QUERY_LIMITED_INFORMATION,
        false,
        expected_parent_pid,
    )
    .map_err(|err| {
        AppMgrError::ProtectedTarget(format!(
            "unable to inspect parent process {expected_parent_pid}: {err}"
        ))
    })?;

    let parent_exe = query_process_image_path(proc_handle.0)?;
    let parent_key = canonical_exe_key(&parent_exe)?;
    if parent_key != expected_key {
        return Err(AppMgrError::ProtectedTarget(format!(
            "parent process image mismatch for pid {expected_parent_pid}"
        )));
    }
    Ok(())
}

fn query_process_image_path(process: HANDLE) -> AppMgrResult<PathBuf> {
    let mut cap = 4096usize;
    for _ in 0..2 {
        let mut buf = vec![0u16; cap];
        let mut len = buf.len() as u32;
        let res = unsafe {
            QueryFullProcessImageNameW(
                process,
                PROCESS_NAME_WIN32,
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
        };
        if res.is_ok() {
            let used = (len as usize).min(buf.len());
            if used == 0 {
                return Err(AppMgrError::Io("empty parent process image path".into()));
            }
            return Ok(PathBuf::from(OsString::from_wide(&buf[..used])));
        }
        cap = 32_768;
    }
    Err(AppMgrError::Io(
        "QueryFullProcessImageNameW failed for parent process".into(),
    ))
}

fn canonical_exe_key(path: &Path) -> AppMgrResult<String> {
    if !path.is_absolute() {
        return Err(AppMgrError::InvalidInput(format!(
            "executable path must be absolute: {}",
            path.display()
        )));
    }
    let canonical = std::fs::canonicalize(path).map_err(|err| {
        AppMgrError::NotFound(format!(
            "cannot canonicalize executable {}: {err}",
            path.display()
        ))
    })?;
    let raw = canonical.to_string_lossy();
    let stripped = if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else {
        raw.strip_prefix(r"\\?\").unwrap_or(&raw).to_owned()
    };
    Ok(stripped.replace('/', r"\").to_ascii_lowercase())
}

/// Encodes `value` into a length-prefixed JSON frame bounded by [`MAX_WORKER_PIPE_MESSAGE_BYTES`].
pub fn encode_pipe_frame<T: Serialize>(value: &T) -> AppMgrResult<Vec<u8>> {
    let body = serde_json::to_vec(value)
        .map_err(|e| AppMgrError::InvalidInput(format!("serialize pipe frame: {e}")))?;
    if body.is_empty() || body.len() > MAX_WORKER_PIPE_MESSAGE_BYTES {
        return Err(AppMgrError::InvalidInput(format!(
            "pipe frame size {} exceeds limit {MAX_WORKER_PIPE_MESSAGE_BYTES}",
            body.len()
        )));
    }
    let mut frame = Vec::with_capacity(4 + body.len());
    frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
    frame.extend_from_slice(&body);
    Ok(frame)
}

/// Decodes a length-prefixed JSON frame bounded by [`MAX_WORKER_PIPE_MESSAGE_BYTES`].
pub fn decode_pipe_frame<T: DeserializeOwned>(frame: &[u8]) -> AppMgrResult<T> {
    if frame.len() < 4 {
        return Err(AppMgrError::InvalidInput(
            "truncated pipe frame header".into(),
        ));
    }
    let len = u32::from_le_bytes([frame[0], frame[1], frame[2], frame[3]]) as usize;
    if len == 0 || len > MAX_WORKER_PIPE_MESSAGE_BYTES {
        return Err(AppMgrError::InvalidInput(format!(
            "pipe frame length {len} exceeds limit {MAX_WORKER_PIPE_MESSAGE_BYTES}"
        )));
    }
    if frame.len() != 4 + len {
        return Err(AppMgrError::InvalidInput(format!(
            "pipe frame length mismatch: header={len}, actual={}",
            frame.len() - 4
        )));
    }
    serde_json::from_slice(&frame[4..])
        .map_err(|e| AppMgrError::InvalidInput(format!("parse pipe frame JSON: {e}")))
}

struct PipeSecurityDescriptor {
    /// Backing 4-byte-aligned memory for the DACL referenced by `sd`.
    _acl_buf: Vec<u32>,
    sd: SECURITY_DESCRIPTOR,
}

/// Builds a Win32 `SECURITY_DESCRIPTOR` with an explicit DACL granting `GENERIC_READ | GENERIC_WRITE`
/// exclusively to the current process user SID and `BUILTIN\Administrators`.
///
/// Uses pure `Win32_Security` APIs (`InitializeAcl`, `AddAccessAllowedAce`, `CreateWellKnownSid`,
/// `InitializeSecurityDescriptor`, `SetSecurityDescriptorDacl`) without requiring the optional
/// `Win32_Security_Authorization` feature.
fn build_pipe_security_descriptor() -> AppMgrResult<PipeSecurityDescriptor> {
    let token = OwnedHandle::query_process_token(unsafe { GetCurrentProcess() })
        .map_err(|e| AppMgrError::Io(format!("query_process_token failed: {e}")))?;

    let mut needed = 0u32;
    let _ = unsafe { GetTokenInformation(token.0, TokenUser, None, 0, &mut needed) };
    let needed_len = needed as usize;
    if needed_len < size_of::<TOKEN_USER>() {
        return Err(AppMgrError::Io(format!(
            "invalid TokenUser buffer length: {needed_len}"
        )));
    }
    let mut user_buf = vec![0u64; needed_len.div_ceil(size_of::<u64>())];
    unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            Some(user_buf.as_mut_ptr().cast()),
            needed,
            &mut needed,
        )
        .map_err(|e| AppMgrError::Io(format!("GetTokenInformation(TokenUser) failed: {e}")))?;
    }
    let user_sid = unsafe { (*(user_buf.as_ptr().cast::<TOKEN_USER>())).User.Sid };

    let mut admin_sid_buf = [0u64; 16];
    let mut admin_sid_len = (admin_sid_buf.len() * size_of::<u64>()) as u32;
    let admin_sid = PSID(admin_sid_buf.as_mut_ptr().cast());
    unsafe {
        CreateWellKnownSid(
            WinBuiltinAdministratorsSid,
            None,
            Some(admin_sid),
            &mut admin_sid_len,
        )
        .map_err(|e| AppMgrError::Io(format!("CreateWellKnownSid(Admins) failed: {e}")))?;
    }

    let user_sid_len = unsafe { GetLengthSid(user_sid) } as usize;
    let admins_len = unsafe { GetLengthSid(admin_sid) } as usize;
    let ace_overhead = size_of::<ACCESS_ALLOWED_ACE>() - size_of::<u32>();
    let acl_bytes = size_of::<ACL>() + ace_overhead + user_sid_len + ace_overhead + admins_len;
    let acl_words = acl_bytes.div_ceil(size_of::<u32>());
    let mut acl_buf = vec![0u32; acl_words];
    let acl_len_u32 = (acl_words * size_of::<u32>()) as u32;

    let acl_ptr = acl_buf.as_mut_ptr().cast::<ACL>();
    let access_mask = GENERIC_READ.0 | GENERIC_WRITE.0;
    let mut sd = SECURITY_DESCRIPTOR::default();
    let sd_ptr = PSECURITY_DESCRIPTOR((&mut sd as *mut SECURITY_DESCRIPTOR).cast());

    unsafe {
        InitializeAcl(acl_ptr, acl_len_u32, ACL_REVISION)
            .map_err(|e| AppMgrError::Io(format!("InitializeAcl failed: {e}")))?;
        AddAccessAllowedAce(acl_ptr, ACL_REVISION, access_mask, user_sid)
            .map_err(|e| AppMgrError::Io(format!("AddAccessAllowedAce(user) failed: {e}")))?;
        AddAccessAllowedAce(acl_ptr, ACL_REVISION, access_mask, admin_sid)
            .map_err(|e| AppMgrError::Io(format!("AddAccessAllowedAce(admins) failed: {e}")))?;
        InitializeSecurityDescriptor(sd_ptr, SECURITY_DESCRIPTOR_REVISION_1)
            .map_err(|e| AppMgrError::Io(format!("InitializeSecurityDescriptor failed: {e}")))?;
        SetSecurityDescriptorDacl(sd_ptr, true, Some(acl_ptr.cast_const()), false)
            .map_err(|e| AppMgrError::Io(format!("SetSecurityDescriptorDacl failed: {e}")))?;
    }

    Ok(PipeSecurityDescriptor {
        _acl_buf: acl_buf,
        sd,
    })
}

/// Single-use parent-side Named Pipe server for one isolated elevated worker invocation.
///
/// Created with `FILE_FLAG_FIRST_PIPE_INSTANCE`, `nMaxInstances = 1`, `PIPE_REJECT_REMOTE_CLIENTS`,
/// and a kernel DACL restricted to the current user and `BUILTIN\Administrators`.
pub struct ElevatedWorkerPipeServer {
    pipe_id: String,
    pipe_name: String,
    token: String,
    handle: OwnedHandle,
}

// SAFETY: Exclusive ownership of a single-instance Win32 Named Pipe kernel handle may safely be
// moved to a dedicated server thread; `OwnedHandle` closes the handle unconditionally on Drop.
unsafe impl Send for ElevatedWorkerPipeServer {}

impl ElevatedWorkerPipeServer {
    /// Creates a new pipe server with freshly generated CSPRNG pipe ID and 256-bit session token.
    pub fn create() -> AppMgrResult<Self> {
        Self::create_with_credentials(generate_worker_pipe_id(), generate_worker_session_token())
    }

    /// Creates a new pipe server with explicit validated `pipe_id` and `token`.
    pub fn create_with_credentials(pipe_id: String, token: String) -> AppMgrResult<Self> {
        validate_pipe_id(&pipe_id)?;
        validate_session_token(&token)?;
        let pipe_name = elevated_pipe_name(&pipe_id)?;
        let mut sd_holder = build_pipe_security_descriptor()?;
        let sa = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: (&mut sd_holder.sd as *mut SECURITY_DESCRIPTOR).cast(),
            bInheritHandle: false.into(),
        };
        let wide: Vec<u16> = pipe_name.encode_utf16().chain(std::iter::once(0)).collect();
        let raw = unsafe {
            CreateNamedPipeW(
                PCWSTR(wide.as_ptr()),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                PIPE_BUFFER_BYTES,
                PIPE_BUFFER_BYTES,
                5_000,
                Some(&sa),
            )
        };
        let handle = OwnedHandle::from_raw(raw).ok_or_else(|| {
            AppMgrError::Io(format!(
                "CreateNamedPipeW failed for {pipe_name}: {}",
                std::io::Error::last_os_error()
            ))
        })?;
        Ok(Self {
            pipe_id,
            pipe_name,
            token,
            handle,
        })
    }

    /// Returns the pipe identifier (`<id>`).
    pub fn pipe_id(&self) -> &str {
        &self.pipe_id
    }

    /// Returns the full Win32 pipe path (`\\.\pipe\NanoDockElevatedWorker_<id>`).
    pub fn pipe_name(&self) -> &str {
        &self.pipe_name
    }

    /// Returns the one-time 64-hex session token.
    pub fn token(&self) -> &str {
        &self.token
    }

    /// Waits for the elevated worker to connect, writes `envelope`, and reads back its result.
    pub fn accept_and_exchange(
        &self,
        envelope: &WorkerPipeEnvelope,
    ) -> AppMgrResult<ElevatedOpResult> {
        self.accept_connection()?;
        let write_res = write_pipe_message(self.handle.0, envelope, false);
        let outcome = match write_res {
            Ok(()) => read_pipe_message::<ElevatedOpResult>(self.handle.0),
            Err(err) => Err(err),
        };
        let _ = unsafe { DisconnectNamedPipe(self.handle.0) };
        outcome
    }

    /// Test helper: accepts a connection, writes raw wire bytes, and reads back the worker result.
    #[cfg(test)]
    pub(crate) fn accept_send_raw_and_read_result(
        &self,
        raw_bytes: &[u8],
    ) -> AppMgrResult<ElevatedOpResult> {
        self.accept_connection()?;
        let write_res = write_raw_pipe_bytes(self.handle.0, raw_bytes, false);
        let outcome = match write_res {
            Ok(()) => read_pipe_message::<ElevatedOpResult>(self.handle.0),
            Err(err) => Err(err),
        };
        let _ = unsafe { DisconnectNamedPipe(self.handle.0) };
        outcome
    }

    fn accept_connection(&self) -> AppMgrResult<()> {
        match unsafe { ConnectNamedPipe(self.handle.0, None) } {
            Ok(()) => Ok(()),
            Err(err) if err.code() == ERROR_PIPE_CONNECTED.to_hresult() => Ok(()),
            Err(err) => Err(AppMgrError::Io(format!("ConnectNamedPipe failed: {err}"))),
        }
    }
}

/// Short-lived elevated worker entrypoint for `--elevated-worker --pipe <id>`.
///
/// Reads [`ELEVATED_TOKEN_ENV`] and [`ELEVATED_PARENT_PID_ENV`], verifies parent executable identity,
/// connects to the pipe, executes a single validated operation, writes the result, and exits (`0`/`1`).
pub fn run_elevated_worker_pipe(pipe_id: &str) -> i32 {
    let Ok(expected_token) = std::env::var(ELEVATED_TOKEN_ENV) else {
        return 1;
    };
    let Ok(parent_pid_raw) = std::env::var(ELEVATED_PARENT_PID_ENV) else {
        return 1;
    };
    let Ok(expected_parent_pid) = parent_pid_raw.trim().parse::<u32>() else {
        return 1;
    };
    let Ok(self_exe) = std::env::current_exe() else {
        return 1;
    };
    run_elevated_worker_pipe_with_context(
        pipe_id,
        &expected_token,
        expected_parent_pid,
        &self_exe,
    )
}

/// Executes the elevated worker pipe protocol with explicit authentication context (also used by
/// concurrent loopback unit tests without mutating process-wide environment variables).
pub fn run_elevated_worker_pipe_with_context(
    pipe_id: &str,
    expected_token: &str,
    expected_parent_pid: u32,
    expected_exe: &Path,
) -> i32 {
    if validate_pipe_id(pipe_id).is_err()
        || validate_session_token(expected_token).is_err()
        || verify_parent_process(expected_parent_pid, expected_exe).is_err()
    {
        return 1;
    }
    let Ok(pipe_name) = elevated_pipe_name(pipe_id) else {
        return 1;
    };
    let Ok(pipe) = connect_worker_pipe(&pipe_name, expected_parent_pid) else {
        return 1;
    };

    let result = match read_pipe_message::<WorkerPipeEnvelope>(pipe.0) {
        Ok(envelope) => {
            handle_worker_envelope(&envelope, expected_token, expected_parent_pid, expected_exe)
        }
        Err(err) => ElevatedOpResult {
            ok: false,
            message: format!("rejected worker pipe frame: {err}"),
            details: Vec::new(),
        },
    };
    let ok = result.ok;
    if write_pipe_message(pipe.0, &result, true).is_err() {
        return 1;
    }
    if ok { 0 } else { 1 }
}

/// Single-line CLI dispatcher intended for the top of `shell-app/src/main.rs`.
///
/// Handles both the isolated `--elevated-worker --pipe <id>` (or `--pipe=<id>`) protocol and the
/// legacy `--appmgr-elevated <req.json> <res.json>` exchange mode. Malformed invocations carrying
/// either elevated flag fail closed with `Some(1)` so an elevated process never falls through into
/// launching the desktop shell GUI. Returns `None` for normal non-elevated invocations.
pub fn dispatch_elevated_worker_cli(args: &[String]) -> Option<i32> {
    if let Some(pipe_id) = parse_elevated_worker_args(args) {
        return Some(run_elevated_worker_pipe(&pipe_id));
    }
    if args.iter().any(|a| a == ELEVATED_WORKER_FLAG) {
        return Some(1);
    }
    if let Some(flag_pos) = args.iter().position(|a| a == ELEVATED_CLI_FLAG) {
        if args.len() == 3 && flag_pos == 0 {
            return Some(run_elevated_helper_files(
                Path::new(&args[1]),
                Path::new(&args[2]),
            ));
        }
        return Some(1);
    }
    None
}

fn handle_worker_envelope(
    envelope: &WorkerPipeEnvelope,
    expected_token: &str,
    expected_parent_pid: u32,
    expected_exe: &Path,
) -> ElevatedOpResult {
    if !constant_time_eq(envelope.token.as_bytes(), expected_token.as_bytes()) {
        return ElevatedOpResult {
            ok: false,
            message: "elevated worker session token mismatch".into(),
            details: Vec::new(),
        };
    }
    if envelope.parent_pid != expected_parent_pid {
        return ElevatedOpResult {
            ok: false,
            message: "elevated worker parent PID mismatch".into(),
            details: Vec::new(),
        };
    }
    if let Err(err) = verify_parent_process(envelope.parent_pid, expected_exe) {
        return ElevatedOpResult {
            ok: false,
            message: format!("parent process verification failed: {err}"),
            details: Vec::new(),
        };
    }
    if let Err(err) = validate_elevated_request(&envelope.request) {
        return ElevatedOpResult {
            ok: false,
            message: format!("invalid elevated request: {err}"),
            details: Vec::new(),
        };
    }
    execute_elevated_op(&envelope.request)
}

fn connect_worker_pipe(pipe_name: &str, expected_parent_pid: u32) -> AppMgrResult<OwnedHandle> {
    let wide: Vec<u16> = pipe_name.encode_utf16().chain(std::iter::once(0)).collect();
    let deadline = Instant::now() + CLIENT_CONNECT_TIMEOUT;

    loop {
        let open_res = unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                GENERIC_READ.0 | GENERIC_WRITE.0,
                FILE_SHARE_NONE,
                None,
                OPEN_EXISTING,
                SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                None,
            )
        };
        match open_res {
            Ok(raw) => {
                let handle = OwnedHandle::from_raw(raw).ok_or_else(|| {
                    AppMgrError::Io("CreateFileW returned invalid pipe handle".into())
                })?;
                let mut server_pid = 0u32;
                unsafe { GetNamedPipeServerProcessId(handle.0, &mut server_pid) }.map_err(
                    |e| AppMgrError::Io(format!("GetNamedPipeServerProcessId failed: {e}")),
                )?;
                if server_pid != expected_parent_pid {
                    return Err(AppMgrError::ProtectedTarget(format!(
                        "pipe server PID {server_pid} does not match expected parent {expected_parent_pid}"
                    )));
                }
                return Ok(handle);
            }
            Err(err) if Instant::now() < deadline => {
                if err.code() == ERROR_PIPE_BUSY.to_hresult() {
                    let _ = unsafe { WaitNamedPipeW(PCWSTR(wide.as_ptr()), 250) };
                } else if err.code() == ERROR_FILE_NOT_FOUND.to_hresult() {
                    std::thread::sleep(Duration::from_millis(20));
                } else {
                    return Err(AppMgrError::Io(format!(
                        "CreateFileW({pipe_name}) failed: {err}"
                    )));
                }
            }
            Err(err) => {
                return Err(AppMgrError::Io(format!(
                    "timed out connecting to {pipe_name}: {err}"
                )));
            }
        }
    }
}

fn write_pipe_message<T: Serialize>(handle: HANDLE, value: &T, flush: bool) -> AppMgrResult<()> {
    let frame = encode_pipe_frame(value)?;
    write_raw_pipe_bytes(handle, &frame, flush)
}

fn write_raw_pipe_bytes(handle: HANDLE, mut slice: &[u8], flush: bool) -> AppMgrResult<()> {
    while !slice.is_empty() {
        let mut written = 0u32;
        unsafe { WriteFile(handle, Some(slice), Some(&mut written), None) }
            .map_err(|e| AppMgrError::Io(format!("WriteFile(pipe) failed: {e}")))?;
        if written == 0 {
            return Err(AppMgrError::Io("WriteFile(pipe) wrote 0 bytes".into()));
        }
        slice = &slice[written as usize..];
    }
    if flush {
        unsafe { FlushFileBuffers(handle) }
            .map_err(|e| AppMgrError::Io(format!("FlushFileBuffers(pipe) failed: {e}")))?;
    }
    Ok(())
}

fn read_pipe_message<T: DeserializeOwned>(handle: HANDLE) -> AppMgrResult<T> {
    let mut header = [0u8; 4];
    read_exact_pipe_bytes(handle, &mut header)?;
    let len = u32::from_le_bytes(header) as usize;
    if len == 0 || len > MAX_WORKER_PIPE_MESSAGE_BYTES {
        return Err(AppMgrError::InvalidInput(format!(
            "pipe payload size {len} exceeds limit {MAX_WORKER_PIPE_MESSAGE_BYTES}"
        )));
    }
    let mut body = vec![0u8; len];
    read_exact_pipe_bytes(handle, &mut body)?;
    serde_json::from_slice(&body)
        .map_err(|e| AppMgrError::InvalidInput(format!("parse pipe payload JSON: {e}")))
}

fn read_exact_pipe_bytes(handle: HANDLE, mut buf: &mut [u8]) -> AppMgrResult<()> {
    while !buf.is_empty() {
        let mut read = 0u32;
        unsafe { ReadFile(handle, Some(buf), Some(&mut read), None) }
            .map_err(|e| AppMgrError::Io(format!("ReadFile(pipe) failed: {e}")))?;
        if read == 0 {
            return Err(AppMgrError::Io("unexpected EOF while reading pipe".into()));
        }
        buf = &mut buf[read as usize..];
    }
    Ok(())
}
