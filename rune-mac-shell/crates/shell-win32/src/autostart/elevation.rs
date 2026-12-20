//! The UAC child accepts only an operation and the PID of a live copy of this image.
//! The path, current account and task name are always resolved inside the child.

use super::AutostartMode;
use super::registration::{apply_local, executable};
use crate::{
    ComGuard,
    raii::{OwnedHandle, is_current_process_elevated},
};
use std::ffi::OsString;
use windows::Win32::{
    Foundation::{
        E_ACCESSDENIED, E_FAIL, E_INVALIDARG, ERROR_PRIVILEGE_NOT_HELD, HANDLE, WAIT_OBJECT_0,
    },
    Security::{
        GetLengthSid, GetTokenInformation, SECURITY_MAX_SID_SIZE, TOKEN_ELEVATION_TYPE,
        TOKEN_USER, TokenElevationType, TokenElevationTypeLimited, TokenUser,
    },
    System::Threading::{
        GetCurrentProcess, GetExitCodeProcess, INFINITE, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW, WaitForSingleObject,
    },
    UI::{
        Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
        WindowsAndMessaging::SW_HIDE,
    },
};
use windows_core::{Error, HRESULT, HSTRING, PCWSTR, PWSTR, Result, w};

const HELPER: &str = "--nanodock-autostart";
const INSTALL_AUTOSTART_ELEVATED_FLAG: &str = "--install-autostart-elevated";
const REMOVE_AUTOSTART_FLAG: &str = "--remove-autostart";
const MODES: [(AutostartMode, &str); 3] = [
    (AutostartMode::Off, "off"),
    (AutostartMode::CurrentUserRun, "user"),
    (AutostartMode::ScheduledTaskElevated, "admin"),
];
// Avoid mistaking normal exit codes, crashes or an interrupted helper for a commit.
const COMMITTED: u32 = 0x4E44_0000;

fn has_linked_admin_token() -> Result<bool> {
    let token = OwnedHandle::query_process_token(unsafe { GetCurrentProcess() })?;
    let mut kind = TOKEN_ELEVATION_TYPE::default();
    let mut length = 0;
    unsafe {
        GetTokenInformation(
            token.0,
            TokenElevationType,
            Some((&raw mut kind).cast()),
            size_of_val(&kind) as u32,
            &mut length,
        )?;
    }
    Ok(kind == TokenElevationTypeLimited)
}

fn user_sid(process: HANDLE) -> Result<Vec<u8>> {
    #[repr(C)]
    struct UserInfo {
        user: TOKEN_USER,
        storage: [u8; SECURITY_MAX_SID_SIZE as usize],
    }
    let token = OwnedHandle::query_process_token(process)?;
    let mut info = UserInfo {
        user: TOKEN_USER::default(),
        storage: [0; SECURITY_MAX_SID_SIZE as usize],
    };
    let mut length = 0;
    // TokenUser writes a pointer into the supplied buffer. Copy the SID before moving it.
    unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            Some((&raw mut info).cast()),
            size_of_val(&info) as u32,
            &mut length,
        )?;
        let sid = info.user.User.Sid;
        Ok(std::slice::from_raw_parts(sid.0.cast::<u8>(), GetLengthSid(sid) as usize).to_vec())
    }
}

fn image(process: HANDLE) -> Result<Vec<u16>> {
    let mut path = vec![0u16; 32768];
    let mut length = path.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut length,
        )?
    };
    path.truncate(length as usize);
    Ok(path)
}

fn session(pid: u32) -> Result<u32> {
    let mut session = 0;
    unsafe { windows::Win32::System::RemoteDesktop::ProcessIdToSessionId(pid, &mut session)? };
    Ok(session)
}

#[derive(PartialEq, Eq)]
struct Caller {
    session: u32,
    sid: Vec<u8>,
    image: Vec<u16>,
}

impl Caller {
    fn inspect(pid: u32, process: HANDLE) -> Result<Self> {
        Ok(Self {
            session: session(pid)?,
            sid: user_sid(process)?,
            image: image(process)?,
        })
    }
}

fn validate_caller(pid: u32) -> Result<()> {
    let denied = || Error::from_hresult(E_ACCESSDENIED);
    if !is_current_process_elevated() || pid == std::process::id() {
        return Err(denied());
    }
    let caller = OwnedHandle::open_process(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
        .map_err(|_| denied())?;
    let current = unsafe { GetCurrentProcess() };
    if Caller::inspect(pid, caller.0)? != Caller::inspect(std::process::id(), current)? {
        return Err(denied());
    }
    Ok(())
}

fn parse_request(args: &[OsString]) -> Option<Result<(AutostartMode, u32)>> {
    if args.first()? != HELPER {
        return None;
    }
    let invalid = || Error::from_hresult(E_INVALIDARG);
    let [_, action, pid] = args else {
        return Some(Err(invalid()));
    };
    let mode = MODES
        .iter()
        .find(|(_, name)| action == *name)
        .map(|(mode, _)| *mode);
    let pid = pid
        .to_str()
        .and_then(|s| s.parse::<u32>().ok())
        .filter(|&p| p != 0);
    Some(mode.zip(pid).ok_or_else(invalid))
}

fn decode_exit(code: u32) -> Result<AutostartMode> {
    if let Some((mode, _)) = MODES.get(code.wrapping_sub(COMMITTED) as usize) {
        return Ok(*mode);
    }
    let hr = HRESULT(code as i32);
    Err(Error::from_hresult(if hr.is_err() { hr } else { E_FAIL }))
}

fn parse_installer_autostart_arg(args: &[OsString]) -> Option<AutostartMode> {
    match args {
        [flag] if flag == INSTALL_AUTOSTART_ELEVATED_FLAG => {
            Some(AutostartMode::ScheduledTaskElevated)
        }
        [flag] if flag == REMOVE_AUTOSTART_FLAG => Some(AutostartMode::Off),
        _ => None,
    }
}

/// Called before shell startup. A malformed or unauthorized request exits immediately.
pub fn dispatch_helper() -> Option<i32> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if let Some(mode) = parse_installer_autostart_arg(&args) {
        let result = if is_current_process_elevated() {
            apply_local(mode).map(|_| 0)
        } else {
            Err(Error::from_hresult(E_ACCESSDENIED))
        };
        return Some(match result {
            Ok(code) => code,
            Err(error) => error.code().0,
        });
    }
    let request = parse_request(&args)?;
    let result = request.and_then(|(mode, pid)| {
        validate_caller(pid)?;
        apply_local(mode)
    });
    Some(match result {
        Ok(previous) => (COMMITTED + previous as u32) as i32,
        Err(error) => error.code().0,
    })
}

pub(super) fn request(mode: AutostartMode) -> Result<AutostartMode> {
    // An over-the-shoulder credential prompt would apply HKCU and Task Scheduler
    // operations to a different account. Only allow same-user split-token consent.
    if !has_linked_admin_token()? {
        return Err(Error::from_hresult(ERROR_PRIVILEGE_NOT_HELD.to_hresult()));
    }
    let _com = ComGuard::init_sta();
    let path = std::env::current_exe()?;
    let file = HSTRING::from(executable(&path)?);
    let action = MODES[mode as usize].1;
    let args = HSTRING::from(format!("{HELPER} {action} {}", std::process::id()));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // The settings worker waits for a definitive commit or failure before saving
    // its settings. The UI thread stays free while Windows displays consent.
    unsafe {
        ShellExecuteExW(&mut info)?;
        let child =
            OwnedHandle::from_raw(info.hProcess).ok_or_else(|| Error::from_hresult(E_FAIL))?;
        if WaitForSingleObject(child.0, INFINITE) != WAIT_OBJECT_0 {
            return Err(Error::from_thread());
        }
        let mut code = 0;
        GetExitCodeProcess(child.0, &mut code)?;
        decode_exit(code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elevation_identity_includes_user_session_and_image() {
        // The only OS query in this test reads this test process's own token.
        let current =
            || Caller::inspect(std::process::id(), unsafe { GetCurrentProcess() }).unwrap();
        let expected = current();
        assert!(expected == current());
        assert!(
            expected
                != Caller {
                    session: expected.session.wrapping_add(1),
                    ..current()
                }
        );
        assert!(
            expected
                != Caller {
                    sid: vec![],
                    ..current()
                }
        );
        assert!(
            expected
                != Caller {
                    image: vec![],
                    ..current()
                }
        );
        assert_eq!(
            validate_caller(std::process::id()).unwrap_err().code(),
            E_ACCESSDENIED
        );
    }

    #[test]
    fn helper_accepts_only_fixed_actions_and_a_pid() {
        for (mode, name) in MODES {
            let args = [HELPER.into(), name.into(), "123".into()];
            assert_eq!(parse_request(&args).unwrap().unwrap(), (mode, 123));
            assert_eq!(decode_exit(COMMITTED + mode as u32).unwrap(), mode);
        }
        assert!(parse_request(&["--snap".into()]).is_none());
        assert_eq!(
            parse_installer_autostart_arg(&[INSTALL_AUTOSTART_ELEVATED_FLAG.into()]),
            Some(AutostartMode::ScheduledTaskElevated)
        );
        assert_eq!(
            parse_installer_autostart_arg(&[REMOVE_AUTOSTART_FLAG.into()]),
            Some(AutostartMode::Off)
        );
        assert_eq!(
            parse_installer_autostart_arg(&[
                INSTALL_AUTOSTART_ELEVATED_FLAG.into(),
                "extra".into()
            ]),
            None
        );
        for tail in [
            "admin",
            "user 0",
            "user administrator",
            "admin 12 extra",
            "C:\\other.exe 12",
        ] {
            let args = std::iter::once(HELPER)
                .chain(tail.split_whitespace())
                .map(OsString::from)
                .collect::<Vec<_>>();
            assert_eq!(
                parse_request(&args).unwrap().unwrap_err().code(),
                E_INVALIDARG
            );
        }
        assert!(decode_exit(0).is_err());
        assert_eq!(
            decode_exit(E_ACCESSDENIED.0 as u32).unwrap_err().code(),
            E_ACCESSDENIED
        );
    }
}
