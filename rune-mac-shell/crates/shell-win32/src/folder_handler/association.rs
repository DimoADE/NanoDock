//! Publish a private verb only after its command and rollback data are complete.
use std::sync::Mutex;
use windows::Win32::Foundation::{E_ACCESSDENIED, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
use windows_core::{Error, Result};
use windows_registry::{CURRENT_USER, Key};

const CLASSES: [&str; 2] = [r"Directory\shell", r"Drive\shell"];
const ROOT: &str = r"Software\Classes";
const VERB: &str = "NanoDock.OpenFolder";
const OWNER: &str = "NanoDock.Owner";
const PREVIOUS: &str = "NanoDock.Previous";
static CHANGE: Mutex<()> = Mutex::new(());

fn optional<T>(result: Result<T>) -> Result<Option<T>> {
    match result {
        Err(e)
            if e.code() == ERROR_FILE_NOT_FOUND.to_hresult()
                || e.code() == ERROR_PATH_NOT_FOUND.to_hresult() =>
        {
            Ok(None)
        }
        other => other.map(Some),
    }
}

fn command() -> Result<String> {
    let exe = std::env::current_exe()?;
    // The final dot keeps a drive root's backslash away from the closing quote.
    Ok(format!(r#""{}" --nanofiles-folder "%1\.""#, exe.display()))
}

fn install_one(shell: &Key, cmd: &str) -> Result<()> {
    let previous = optional(shell.get_value(""))?;
    let owned = shell.get_string("").is_ok_and(|s| s == VERB);
    if let Some(existing) = optional(shell.open(VERB))? {
        if existing.get_u32(OWNER)? != 1 || !owned {
            return Err(Error::from_hresult(E_ACCESSDENIED));
        }
        return existing.create("command")?.set_string("", cmd);
    }
    if owned {
        return Err(Error::from_hresult(E_ACCESSDENIED));
    }
    let verb = shell.create(VERB)?;
    verb.set_u32(OWNER, 1)?;
    if let Some(original) = previous {
        verb.set_value(PREVIOUS, &original)?;
    }
    verb.set_string("", "NanoFiles")?;
    verb.create("command")?.set_string("", cmd)?;
    shell.set_string("", VERB)
}

fn undo_one(shell: &Key) -> Result<()> {
    let Some(verb) = optional(shell.open(VERB))? else {
        return Ok(());
    };
    if optional(verb.get_u32(OWNER))? != Some(1) {
        return Ok(());
    }
    // A different default chosen after activation belongs to the user.
    if optional(shell.get_string(""))?.as_deref() == Some(VERB) {
        match optional(verb.get_value(PREVIOUS))? {
            Some(value) => shell.set_value("", &value)?,
            None => {
                optional(shell.remove_value(""))?;
            }
        }
    }
    drop(verb);
    shell.remove_tree(VERB)
}

fn undo_all(root: &Key) -> Result<bool> {
    let mut changed = false;
    let mut error = None;
    for class in CLASSES {
        let result = (|| -> Result<()> {
            if optional(root.open(format!(r"{class}\{VERB}")))?.is_some() {
                undo_one(&root.options().read().write().open(class)?)?;
                changed = true;
            }
            Ok(())
        })();
        if let Err(e) = result {
            error = Some(e);
        }
    }
    error.map_or(Ok(changed), Err)
}

fn apply(root: &Key, cmd: &str) -> Result<()> {
    for class in CLASSES {
        if let Err(e) = root.create(class).and_then(|key| install_one(&key, cmd)) {
            let _ = undo_all(root);
            return Err(e);
        }
    }
    Ok(())
}

pub fn registered() -> bool {
    let Ok(cmd) = command() else { return false };
    CLASSES.iter().all(|class| {
        CURRENT_USER
            .open(format!(r"{ROOT}\{class}"))
            .is_ok_and(|key| {
                key.get_string("").is_ok_and(|value| value == VERB)
                    && key
                        .open(format!(r"{VERB}\command"))
                        .and_then(|k| k.get_string(""))
                        .is_ok_and(|v| v == cmd)
            })
    })
}

pub(super) fn set(enabled: bool) -> Result<()> {
    let _guard = CHANGE.lock().unwrap_or_else(|e| e.into_inner());
    change(enabled)
}

fn change(enabled: bool) -> Result<()> {
    let changed = if enabled {
        apply(&CURRENT_USER.create(ROOT)?, &command()?)?;
        true
    } else if let Some(root) = optional(CURRENT_USER.open(ROOT))? {
        undo_all(&root)?
    } else {
        false
    };
    if changed {
        unsafe {
            SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
        }
    }
    Ok(())
}

pub(super) fn emergency_restore() {
    // A panic hook can run on the same thread that was updating the registry.
    if let Ok(_guard) = CHANGE.try_lock() {
        let _ = change(false);
    }
}

pub fn restore() {
    if let Err(err) = set(false) {
        crate::log_warn(format!(
            "NanoFiles could not restore folder associations: {err}"
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_registry_fixture_restores_absent_and_existing_values_and_rolls_back() {
        let path = format!(
            r"Software\NanoDock-Test-{}-folder-verbs",
            std::process::id()
        );
        let root = CURRENT_USER.create(&path).unwrap();
        let folder = root.create(CLASSES[0]).unwrap();
        let drive = root.create(CLASSES[1]).unwrap();
        folder.set_string("", "OtherManager").unwrap();
        apply(&root, "test").unwrap();
        apply(&root, "test-updated").unwrap();
        assert_eq!(folder.get_string("").unwrap(), VERB);
        undo_all(&root).unwrap();
        assert_eq!(folder.get_string("").unwrap(), "OtherManager");
        assert!(optional(drive.get_value("")).unwrap().is_none());
        apply(&root, "test").unwrap();
        folder.set_string("", "ChangedLater").unwrap();
        undo_all(&root).unwrap();
        assert_eq!(folder.get_string("").unwrap(), "ChangedLater");
        drive
            .create(VERB)
            .unwrap()
            .set_string("", "foreign")
            .unwrap();
        assert!(apply(&root, "test").is_err());
        assert_eq!(folder.get_string("").unwrap(), "ChangedLater");
        assert_eq!(drive.open(VERB).unwrap().get_string("").unwrap(), "foreign");
        CURRENT_USER.remove_tree(path).unwrap();
    }
}
