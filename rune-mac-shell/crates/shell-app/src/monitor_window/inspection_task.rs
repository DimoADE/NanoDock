//! Per-user, on-demand inspection. The approved reader lives under Program Files,
//! including when the main application was installed in a user-writable directory.
use std::os::windows::fs::MetadataExt;
use std::path::PathBuf;
use std::{env, fs};

use shell_win32::{ComGuard, OwnedCoTaskMemPwstr, OwnedHandle, is_current_process_elevated};
use windows::Win32::{
    Foundation::{
        E_ACCESSDENIED, E_FAIL, ERROR_FILE_NOT_FOUND, HANDLE, HLOCAL, LocalFree, VARIANT_FALSE,
        VARIANT_TRUE,
    },
    Security::{
        Authorization::ConvertSidToStringSidW, GetTokenInformation, SECURITY_MAX_SID_SIZE,
        TOKEN_USER, TokenUser,
    },
    Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT,
    System::{
        Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
        TaskScheduler::*,
        Threading::GetCurrentProcess,
        Variant::VARIANT,
    },
    UI::Shell::{FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, SHGetKnownFolderPath},
};
use windows_core::{BSTR, Interface, PWSTR, Result};

pub(super) const READER: &str = "--nanomonitor-authorized-inspection";
const ARGUMENTS: &str = "--nanomonitor-authorized-inspection $(Arg0)";

pub(super) fn user_sid(process: HANDLE) -> Result<String> {
    #[repr(C)]
    struct UserInfo {
        user: TOKEN_USER,
        storage: [u8; SECURITY_MAX_SID_SIZE as usize],
    }
    let mut info = UserInfo {
        user: TOKEN_USER::default(),
        storage: [0; SECURITY_MAX_SID_SIZE as usize],
    };
    let token = OwnedHandle::query_process_token(process)?;
    let mut length = 0;
    let mut sid = PWSTR::null();
    unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            Some((&raw mut info).cast()),
            size_of_val(&info) as u32,
            &mut length,
        )?;
        ConvertSidToStringSidW(info.user.User.Sid, &mut sid)?;
        let value = sid.to_string();
        LocalFree(Some(HLOCAL(sid.0.cast())));
        Ok(value?)
    }
}

struct Scheduler {
    service: ITaskService,
    folder: ITaskFolder,
    name: BSTR,
    sid: String,
    reader: PathBuf,
    _com: ComGuard,
}

impl Scheduler {
    fn connect() -> Result<Self> {
        let com = ComGuard::init_mta();
        let empty = VARIANT::default();
        unsafe {
            let sid = user_sid(GetCurrentProcess())?;
            let program_files = OwnedCoTaskMemPwstr(SHGetKnownFolderPath(
                &FOLDERID_ProgramFiles,
                KF_FLAG_DEFAULT,
                None,
            )?);
            let reader = PathBuf::from(program_files.to_string_lossy())
                .join(format!("NanoMonitor Inspection - {sid}"))
                .join("NanoMonitor.exe");
            let service: ITaskService =
                CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
            service.Connect(&empty, &empty, &empty, &empty)?;
            let folder = service.GetFolder(&BSTR::from(r"\"))?;
            Ok(Self {
                service,
                folder,
                name: BSTR::from(format!("NanoMonitor Inspection - {sid}")),
                sid,
                reader,
                _com: com,
            })
        }
    }

    fn find(&self) -> Result<Option<(IRegisteredTask, String)>> {
        unsafe {
            let task = match self.folder.GetTask(&self.name) {
                Err(e) if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() => return Ok(None),
                other => other?,
            };
            let source = self.validate(&task.Definition()?)?;
            Ok(Some((task, source)))
        }
    }

    fn validate(&self, def: &ITaskDefinition) -> Result<String> {
        unsafe {
            let actions = def.Actions()?;
            let mut count = 0;
            actions.Count(&mut count)?;
            let mut triggers = 0;
            def.Triggers()?.Count(&mut triggers)?;
            if count != 1 || triggers != 0 {
                return Err(E_ACCESSDENIED.into());
            }
            let action: IExecAction = actions.get_Item(1)?.cast()?;
            let mut exe = BSTR::default();
            let mut args = BSTR::default();
            let mut source = BSTR::default();
            action.Path(&mut exe)?;
            action.Arguments(&mut args)?;
            def.Data(&mut source)?;
            let principal = def.Principal()?;
            let mut level = TASK_RUNLEVEL_TYPE::default();
            let mut logon = TASK_LOGON_TYPE::default();
            principal.RunLevel(&mut level)?;
            principal.LogonType(&mut logon)?;
            if !exe
                .to_string()
                .eq_ignore_ascii_case(&self.reader.to_string_lossy())
                || args != ARGUMENTS
                || source.is_empty()
                || level != TASK_RUNLEVEL_HIGHEST
                || logon != TASK_LOGON_INTERACTIVE_TOKEN
            {
                return Err(E_ACCESSDENIED.into());
            }
            Ok(source.to_string())
        }
    }

    fn definition(&self, source: &std::path::Path) -> Result<ITaskDefinition> {
        unsafe {
            let def = self.service.NewTask(0)?;
            def.SetData(&BSTR::from(source.to_string_lossy().as_ref()))?;
            let principal = def.Principal()?;
            principal.SetUserId(&BSTR::from(self.sid.as_str()))?;
            principal.SetLogonType(TASK_LOGON_INTERACTIVE_TOKEN)?;
            principal.SetRunLevel(TASK_RUNLEVEL_HIGHEST)?;
            let action: IExecAction = def.Actions()?.Create(TASK_ACTION_EXEC)?.cast()?;
            action.SetPath(&BSTR::from(self.reader.to_string_lossy().as_ref()))?;
            action.SetArguments(&BSTR::from(ARGUMENTS))?;
            let options = def.Settings()?;
            options.SetAllowDemandStart(VARIANT_TRUE)?;
            options.SetMultipleInstances(TASK_INSTANCES_PARALLEL)?;
            options.SetDisallowStartIfOnBatteries(VARIANT_FALSE)?;
            options.SetStopIfGoingOnBatteries(VARIANT_FALSE)?;
            options.SetExecutionTimeLimit(&BSTR::from("PT30S"))?;
            Ok(def)
        }
    }

    fn register(&self, update: bool) -> Result<()> {
        let empty = VARIANT::default();
        let source = env::current_exe()?;
        let def = self.definition(&source)?;
        let folder = self.reader.parent().ok_or(E_FAIL)?;
        fs::create_dir_all(folder)?;
        if folder.symlink_metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
            return Err(E_ACCESSDENIED.into());
        }
        // Never register a mutable per-user installation as the elevated action.
        let staged = folder.join(format!("NanoMonitor-{}.new", std::process::id()));
        let mut input = fs::File::open(&source)?;
        let mut output = fs::File::create_new(&staged)?;
        let copy = std::io::copy(&mut input, &mut output);
        drop(output);
        if let Err(error) = copy.and_then(|_| fs::rename(&staged, &self.reader)) {
            let _ = fs::remove_file(staged);
            return Err(error.into());
        }
        unsafe {
            // Allow the non-elevated user to query and run this fixed task only.
            let acl = format!("D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;GRGX;;;{})", self.sid);
            let mode = if update { TASK_UPDATE } else { TASK_CREATE };
            self.folder.RegisterTaskDefinition(
                &self.name,
                &def,
                mode.0 | TASK_DONT_ADD_PRINCIPAL_ACE.0,
                &empty,
                &empty,
                TASK_LOGON_INTERACTIVE_TOKEN,
                &VARIANT::from(acl.as_str()),
            )?;
        }
        Ok(())
    }

    fn for_current_app(&self) -> Result<Option<IRegisteredTask>> {
        let Some((task, source)) = self.find()? else {
            return Ok(None);
        };
        if !source.eq_ignore_ascii_case(&env::current_exe()?.to_string_lossy())
            || !self.reader.is_file()
            || !unsafe { task.Enabled()? }.as_bool()
        {
            return Ok(None);
        }
        Ok(Some(task))
    }

    fn remove_reader(&self) {
        if let Some(folder) = self.reader.parent()
            && folder
                .symlink_metadata()
                .is_ok_and(|m| m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0)
        {
            let _ = fs::remove_file(&self.reader);
            let _ = fs::remove_dir(folder);
        }
    }
}

pub(super) fn enabled() -> Result<bool> {
    Ok(Scheduler::connect()?.for_current_app()?.is_some())
}

pub(super) fn configure(enable: bool) -> Result<()> {
    if !is_current_process_elevated() {
        return Err(E_ACCESSDENIED.into());
    }
    let scheduler = Scheduler::connect()?;
    let existing = scheduler.find()?;
    if enable {
        let result = scheduler.register(existing.is_some());
        if result.is_err() && existing.is_none() {
            scheduler.remove_reader();
        }
        return result;
    }
    if existing.is_some() {
        unsafe { scheduler.folder.DeleteTask(&scheduler.name, 0)? };
    }
    scheduler.remove_reader();
    Ok(())
}

pub(super) fn launch(handle: usize) -> Result<()> {
    let scheduler = Scheduler::connect()?;
    let task = scheduler.for_current_app()?.ok_or(E_ACCESSDENIED)?;
    let key = format!("{}:{handle}", std::process::id());
    unsafe { task.Run(&VARIANT::from(key.as_str()))? };
    Ok(())
}

pub(super) fn approved_source() -> Result<String> {
    let scheduler = Scheduler::connect()?;
    if env::current_exe()? != scheduler.reader {
        return Err(E_ACCESSDENIED.into());
    }
    let (task, source) = scheduler.find()?.ok_or(E_ACCESSDENIED)?;
    if !unsafe { task.Enabled()? }.as_bool() {
        return Err(E_ACCESSDENIED.into());
    }
    Ok(source)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_identity_is_per_user_and_action_is_fixed() {
        let scheduler = Scheduler::connect().unwrap();
        assert!(scheduler.sid.starts_with("S-1-"));
        assert!(scheduler.name.to_string().ends_with(&scheduler.sid));
        assert!(scheduler.reader.is_absolute());
        assert_ne!(scheduler.reader, env::current_exe().unwrap());
        assert_eq!(ARGUMENTS, format!("{READER} $(Arg0)"));
        assert!(approved_source().is_err());
        // Round-trip through the real scheduler's XML codec without registering a task.
        let source = env::current_exe().unwrap();
        let definition = scheduler.definition(&source).unwrap();
        unsafe {
            let mut xml = BSTR::default();
            definition.XmlText(&mut xml).unwrap();
            let restored = scheduler.service.NewTask(0).unwrap();
            restored.SetXmlText(&xml).unwrap();
            assert_eq!(
                scheduler.validate(&restored).unwrap(),
                source.to_string_lossy()
            );
            restored
                .Actions()
                .unwrap()
                .Create(TASK_ACTION_EXEC)
                .unwrap();
            assert!(scheduler.validate(&restored).is_err());
        }
    }
}
