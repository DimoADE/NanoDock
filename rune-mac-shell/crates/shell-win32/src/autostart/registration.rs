//! Current-user Run entry and logon task registration with rollback.
use crate::ComGuard;
use super::{AutostartMode, elevation};
use std::path::Path;
use windows::Win32::Foundation::{
    E_ACCESSDENIED, ERROR_ALREADY_EXISTS, ERROR_ELEVATION_REQUIRED, ERROR_FILE_NOT_FOUND,
    VARIANT_FALSE,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::TaskScheduler::*;
use windows::Win32::System::Variant::VARIANT;
use windows_core::{BSTR, Error, Interface, Result};
use windows_registry::CURRENT_USER;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const ENTRY: &str = "NanoDock";

pub(super) fn executable(path: &Path) -> Result<&str> {
    path.to_str()
        .filter(|s| {
            path.is_absolute()
                && !s.contains(['"', '\0', '\n', '\r'])
                && path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
                && path.is_file()
        })
        .ok_or_else(|| {
            windows_core::Error::new(
                windows::Win32::Foundation::E_INVALIDARG,
                "Invalid executable path",
            )
        })
}

fn missing<T>(value: Result<T>) -> Result<Option<T>> {
    match value {
        Err(e) if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() => Ok(None),
        other => other.map(Some),
    }
}

struct Login {
    service: ITaskService,
    folder: ITaskFolder,
    user: BSTR,
    name: BSTR,
    _com: ComGuard,
}

impl Login {
    fn connect() -> Result<Self> {
        let com = ComGuard::init_mta();
        let empty = VARIANT::default();
        unsafe {
            let service: ITaskService =
                CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
            service.Connect(&empty, &empty, &empty, &empty)?;
            let folder = service.GetFolder(&BSTR::from(r"\"))?;
            let domain = service.ConnectedDomain()?;
            let account = service.ConnectedUser()?;
            let user = if domain.is_empty() {
                account.to_string()
            } else {
                format!(r"{domain}\{account}")
            };
            let name = BSTR::from(format!("NanoDock - {}", user.replace('\\', "-")));
            Ok(Self {
                service,
                folder,
                user: user.into(),
                name,
                _com: com,
            })
        }
    }

    fn task(&self, path: &str) -> Result<Option<IRegisteredTask>> {
        let Some(task) = missing(unsafe { self.folder.GetTask(&self.name) })? else {
            return Ok(None);
        };
        unsafe {
            let actions = task.Definition()?.Actions()?;
            let mut count = 0;
            actions.Count(&mut count)?;
            if count != 1 {
                return Err(conflict());
            }
            let action: IExecAction = actions.get_Item(1)?.cast()?;
            let mut target = BSTR::default();
            let mut args = BSTR::default();
            action.Path(&mut target)?;
            action.Arguments(&mut args)?;
            if !args.is_empty() || !target.to_string().eq_ignore_ascii_case(path) {
                return Err(conflict());
            }
        }
        Ok(Some(task))
    }

    fn register(&self, exe: &str, existing: bool) -> Result<()> {
        let empty = VARIANT::default();
        unsafe {
            let definition = self.service.NewTask(0)?;
            let principal = definition.Principal()?;
            principal.SetUserId(&self.user)?;
            principal.SetLogonType(TASK_LOGON_INTERACTIVE_TOKEN)?;
            principal.SetRunLevel(TASK_RUNLEVEL_HIGHEST)?;
            let trigger: ILogonTrigger =
                definition.Triggers()?.Create(TASK_TRIGGER_LOGON)?.cast()?;
            trigger.SetUserId(&self.user)?;
            let action: IExecAction = definition.Actions()?.Create(TASK_ACTION_EXEC)?.cast()?;
            action.SetPath(&BSTR::from(exe))?;
            let options = definition.Settings()?;
            options.SetStopIfGoingOnBatteries(VARIANT_FALSE)?;
            options.SetDisallowStartIfOnBatteries(VARIANT_FALSE)?;
            options.SetExecutionTimeLimit(&BSTR::from("PT0S"))?;
            self.folder.RegisterTaskDefinition(
                &self.name,
                &definition,
                if existing {
                    TASK_UPDATE.0
                } else {
                    TASK_CREATE.0
                },
                &empty,
                &empty,
                TASK_LOGON_INTERACTIVE_TOKEN,
                &empty,
            )?;
        }
        Ok(())
    }
    fn remove(&self) -> Result<()> {
        missing(unsafe { self.folder.DeleteTask(&self.name, 0) }).map(|_| ())
    }
}

fn conflict() -> Error {
    Error::from_hresult(ERROR_ALREADY_EXISTS.to_hresult())
}

fn run_enabled(path: &str) -> Result<bool> {
    let Some(key) = missing(CURRENT_USER.open(RUN_KEY))? else {
        return Ok(false);
    };
    let Some(value) = missing(key.get_string(ENTRY))? else {
        return Ok(false);
    };
    if !value.eq_ignore_ascii_case(&format!("\"{path}\"")) {
        return Err(conflict());
    }
    Ok(true)
}

fn task_mode(task: Option<&IRegisteredTask>, run: bool) -> Result<AutostartMode> {
    if let Some(task) = task
        && unsafe { task.Enabled()? }.as_bool()
    {
        Ok(AutostartMode::ScheduledTaskElevated)
    } else if run {
        Ok(AutostartMode::CurrentUserRun)
    } else {
        Ok(AutostartMode::Off)
    }
}

pub fn read() -> Result<AutostartMode> {
    let exe = std::env::current_exe()?;
    let path = executable(&exe)?;
    let login = Login::connect()?;
    task_mode(login.task(path)?.as_ref(), run_enabled(path)?)
}

fn set_run(path: &str, enabled: bool) -> Result<()> {
    let key = CURRENT_USER.create(RUN_KEY)?;
    if enabled {
        key.set_string(ENTRY, format!("\"{path}\""))
    } else {
        missing(key.remove_value(ENTRY)).map(|_| ())
    }
}

// Commit the scheduler operation last. It is atomic on the service side and
// rollback of a failed request then only requires restoring our own HKCU entry.
fn transition(
    previous_run: bool,
    mode: AutostartMode,
    mut write_run: impl FnMut(bool) -> Result<()>,
    finish_task: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let run = mode == AutostartMode::CurrentUserRun;
    if previous_run == run {
        return finish_task();
    }
    write_run(run)?;
    if let Err(error) = finish_task() {
        write_run(previous_run)?;
        return Err(error);
    }
    Ok(())
}

pub(super) fn apply_local(mode: AutostartMode) -> Result<AutostartMode> {
    let exe = std::env::current_exe()?;
    let path = executable(&exe)?;
    let login = Login::connect()?;
    let task = login.task(path).map_err(|error| {
        if error.code() == E_ACCESSDENIED && !crate::raii::is_current_process_elevated() {
            Error::from_hresult(ERROR_ELEVATION_REQUIRED.to_hresult())
        } else {
            error
        }
    })?;
    if (task.is_some() || mode == AutostartMode::ScheduledTaskElevated)
        && !crate::raii::is_current_process_elevated()
    {
        return Err(Error::from_hresult(ERROR_ELEVATION_REQUIRED.to_hresult()));
    }
    let run = run_enabled(path)?;
    let previous = task_mode(task.as_ref(), run)?;
    transition(
        run,
        mode,
        |enabled| set_run(path, enabled),
        || {
            if mode == AutostartMode::ScheduledTaskElevated {
                login.register(path, task.is_some())
            } else if task.is_some() {
                login.remove()
            } else {
                Ok(())
            }
        },
    )?;
    Ok(previous)
}

/// Apply one setting on a worker and return the actual previous mode for rollback.
/// An inaccessible elevated task must be inspected by the consented child itself.
pub fn change(mode: AutostartMode) -> Result<AutostartMode> {
    route_change(
        mode,
        crate::raii::is_current_process_elevated(),
        apply_local,
        elevation::request,
    )
}

fn route_change(
    mode: AutostartMode,
    elevated: bool,
    local: impl FnOnce(AutostartMode) -> Result<AutostartMode>,
    consent: impl FnOnce(AutostartMode) -> Result<AutostartMode>,
) -> Result<AutostartMode> {
    if elevated {
        return local(mode);
    }
    if mode == AutostartMode::ScheduledTaskElevated {
        return consent(mode);
    }
    match local(mode) {
        Err(e) if e.code() == ERROR_ELEVATION_REQUIRED.to_hresult() => consent(mode),
        other => other,
    }
}

pub fn set(mode: AutostartMode) -> Result<()> {
    change(mode).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elevation_is_limited_to_admin_task_changes_and_never_retried_on_cancel() {
        use AutostartMode::*;
        let cancelled = windows::Win32::Foundation::ERROR_CANCELLED.to_hresult();
        let result = route_change(
            ScheduledTaskElevated,
            false,
            |_| panic!("consent must precede writes"),
            |_| Err(Error::from_hresult(cancelled)),
        );
        assert_eq!(result.unwrap_err().code(), cancelled);
        for target in [Off, CurrentUserRun] {
            assert_eq!(
                route_change(
                    target,
                    false,
                    |_| Ok(Off),
                    |_| panic!("a normal startup change requires no elevation")
                )
                .unwrap(),
                Off
            );
            let elevated_task = route_change(
                target,
                false,
                |_| Err(Error::from_hresult(ERROR_ELEVATION_REQUIRED.to_hresult())),
                |requested| {
                    assert_eq!(requested, target);
                    Ok(ScheduledTaskElevated)
                },
            );
            assert_eq!(elevated_task.unwrap(), ScheduledTaskElevated);
        }
        assert_eq!(
            route_change(
                ScheduledTaskElevated,
                true,
                |_| Ok(CurrentUserRun),
                |_| panic!("an elevated helper must not launch itself")
            )
            .unwrap(),
            CurrentUserRun
        );
    }

    #[test]
    fn startup_transitions_restore_run_on_scheduler_failure() {
        use AutostartMode::*;
        for old_run in [false, true] {
            for mode in [Off, CurrentUserRun, ScheduledTaskElevated] {
                let mut run = old_run;
                let error = transition(
                    old_run,
                    mode,
                    |value| {
                        run = value;
                        Ok(())
                    },
                    || Err(Error::from_hresult(E_ACCESSDENIED)),
                )
                .unwrap_err();
                assert_eq!(error.code(), E_ACCESSDENIED);
                assert_eq!(run, old_run);
                transition(
                    old_run,
                    mode,
                    |value| {
                        run = value;
                        Ok(())
                    },
                    || Ok(()),
                )
                .unwrap();
                assert_eq!(run, mode == CurrentUserRun);
            }
        }
    }

    #[test]
    fn failed_registry_write_cannot_commit_a_task() {
        let failed = transition(
            false,
            AutostartMode::CurrentUserRun,
            |_| Err(Error::from_hresult(E_ACCESSDENIED)),
            || panic!("scheduler mutation should not run"),
        );
        assert_eq!(failed.unwrap_err().code(), E_ACCESSDENIED);
    }

    #[test]
    fn accepts_current_image_and_rejects_relative_or_injected_paths() {
        assert!(executable(&std::env::current_exe().unwrap()).is_ok());
        for path in ["shell-app.exe", "C:\\bad\" --cmd.exe", "C:\\bad.cmd", ""] {
            assert!(executable(Path::new(path)).is_err());
        }
    }
}
