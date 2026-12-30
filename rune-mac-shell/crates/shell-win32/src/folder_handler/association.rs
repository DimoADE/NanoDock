//! Per-user Windows Explorer & folder handler registration under `HKCU\Software\Classes`.
//!
//! Mirrors Arke's non-admin, fully reversible approach:
//! - Private default verb (`NanoDock.OpenFolder`) on `Directory\shell` and `Drive\shell`.
//! - Explicit `open` / `explore` command overrides with empty `DelegateExecute = ""` on
//!   `Folder\shell`, `Directory\shell`, and `Drive\shell` so third-party apps calling
//!   `ShellExecute("open"|"explore", dir)` never bypass NanoFiles via Explorer's COM
//!   `DelegateExecute` handler.
//! - Explorer shell class override on
//!   `CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command` with
//!   `DelegateExecute = ""` so `Win+E` and shell open-new-window launches route to NanoFiles
//!   even when a low-level keyboard hook cannot observe an elevated foreground window.
//!
//! Every modified key stores an ownership marker (`NanoDock.Owner = 1`) and full rollback backup
//! of prior values so disabling, crashing, or running `--restore-explorer` cleanly restores the
//! original Windows Explorer configuration without clobbering third-party changes made later.
use std::sync::Mutex;

use windows::Win32::Foundation::{E_ACCESSDENIED, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
use windows_core::{Error, Result};
use windows_registry::{CURRENT_USER, Key};

const DEFAULT_VERB_CLASSES: [&str; 3] = [r"Folder\shell", r"Directory\shell", r"Drive\shell"];
const FOLDER_COMMAND_OVERRIDES: [(&str, &str); 11] = [
    (r"Folder\shell", "open"),
    (r"Folder\shell", "explore"),
    (r"Folder\shell", "opennewwindow"),
    (r"Folder\shell", "opennewprocess"),
    (r"Folder\shell", "opennewtab"),
    (r"Directory\shell", "open"),
    (r"Directory\shell", "explore"),
    (r"Directory\shell", "opennewwindow"),
    (r"Drive\shell", "open"),
    (r"Drive\shell", "explore"),
    (r"Drive\shell", "opennewwindow"),
];
const CLSID_COMMAND_OVERRIDES: [(&str, &str); 2] = [
    (
        r"CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell",
        "opennewwindow",
    ),
    (
        r"CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell",
        "open",
    ),
];
const FOLDER_CLEANUP_PARENTS: [&str; 4] = [
    r"Folder\shell",
    r"Folder",
    r"Directory\shell",
    r"Drive\shell",
];
const CLSID_CLEANUP_PARENTS: [&str; 2] = [
    r"CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell",
    r"CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}",
];

const ROOT: &str = r"Software\Classes";
const VERB: &str = "NanoDock.OpenFolder";
const OWNER: &str = "NanoDock.Owner";
const PREVIOUS: &str = "NanoDock.Previous";
const PREV_CMD: &str = "NanoDock.PrevCmd";
const PREV_DELEGATE: &str = "NanoDock.PrevDelegate";
const HAD_COMMAND_KEY: &str = "NanoDock.HadCommandKey";
const HAD_VERB_KEY: &str = "NanoDock.HadVerbKey";
const DELEGATE_EXECUTE: &str = "DelegateExecute";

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

fn folder_command() -> Result<String> {
    let exe = std::env::current_exe()?;
    // The final dot keeps a drive root's backslash away from the closing quote.
    Ok(format!(r#""{}" --nanofiles-folder "%1\.""#, exe.display()))
}

fn open_command() -> Result<String> {
    let exe = std::env::current_exe()?;
    Ok(format!(r#""{}" --nanofiles-open "%1""#, exe.display()))
}

fn install_default_verb(shell: &Key, cmd: &str) -> Result<()> {
    let previous = optional(shell.get_value(""))?;
    let owned = shell.get_string("").is_ok_and(|s| s == VERB);
    if let Some(existing) = optional(shell.open(VERB))? {
        if existing.get_u32(OWNER)? != 1 || !owned {
            return Err(Error::from_hresult(E_ACCESSDENIED));
        }
        let cmd_key = existing.create("command")?;
        cmd_key.set_string("", cmd)?;
        cmd_key.set_string(DELEGATE_EXECUTE, "")?;
        return Ok(());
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
    let cmd_key = verb.create("command")?;
    cmd_key.set_string("", cmd)?;
    cmd_key.set_string(DELEGATE_EXECUTE, "")?;
    shell.set_string("", VERB)
}

fn undo_default_verb(shell: &Key) -> Result<bool> {
    let Some(verb) = optional(shell.open(VERB))? else {
        return Ok(false);
    };
    if optional(verb.get_u32(OWNER))? != Some(1) {
        return Ok(false);
    }
    // A different default chosen after activation belongs to the user.
    if optional(shell.get_string(""))?.as_deref() == Some(VERB) {
        match optional(verb.get_value(PREVIOUS))? {
            Some(value) => shell.set_value("", &value)?,
            None => {
                let _ = optional(shell.remove_value(""))?;
            }
        }
    }
    drop(verb);
    shell.remove_tree(VERB)?;
    Ok(true)
}

fn install_command_override(root: &Key, shell_path: &str, verb_name: &str, cmd: &str) -> Result<()> {
    let shell = root.create(shell_path)?;
    let verb_existed = optional(shell.open(verb_name))?.is_some();
    let verb = shell.create(verb_name)?;
    let already_owned = optional(verb.get_u32(OWNER))? == Some(1);
    if !already_owned {
        let cmd_existed = optional(verb.open("command"))?.is_some();
        let prev_cmd = if cmd_existed {
            optional(verb.open("command")?.get_value(""))?
        } else {
            None
        };
        let prev_delegate = if cmd_existed {
            optional(verb.open("command")?.get_value(DELEGATE_EXECUTE))?
        } else {
            None
        };
        verb.set_u32(OWNER, 1)?;
        verb.set_u32(HAD_VERB_KEY, u32::from(verb_existed))?;
        verb.set_u32(HAD_COMMAND_KEY, u32::from(cmd_existed))?;
        if let Some(val) = prev_cmd {
            verb.set_value(PREV_CMD, &val)?;
        }
        if let Some(val) = prev_delegate {
            verb.set_value(PREV_DELEGATE, &val)?;
        }
    }
    let cmd_key = verb.create("command")?;
    cmd_key.set_string("", cmd)?;
    cmd_key.set_string(DELEGATE_EXECUTE, "")?;
    Ok(())
}

fn undo_command_override(root: &Key, shell_path: &str, verb_name: &str) -> Result<bool> {
    let Some(shell) = optional(root.options().read().write().open(shell_path))? else {
        return Ok(false);
    };
    let Some(verb) = optional(shell.options().read().write().open(verb_name))? else {
        return Ok(false);
    };
    if optional(verb.get_u32(OWNER))? != Some(1) {
        return Ok(false);
    }

    let had_verb = optional(verb.get_u32(HAD_VERB_KEY))?.unwrap_or(0) != 0;
    let had_cmd = optional(verb.get_u32(HAD_COMMAND_KEY))?.unwrap_or(0) != 0;
    let prev_cmd = optional(verb.get_value(PREV_CMD))?;
    let prev_delegate = optional(verb.get_value(PREV_DELEGATE))?;

    // Only revert `command` if it still points to NanoDock (don't overwrite another manager).
    let still_ours = optional(verb.open("command"))?.is_some_and(|cmd_key| {
        optional(cmd_key.get_string(""))
            .ok()
            .flatten()
            .is_some_and(|s| s.contains("--nanofiles-folder") || s.contains("--nanofiles-open"))
    });

    if still_ours {
        if had_cmd {
            if let Some(cmd_key) = optional(verb.options().read().write().open("command"))? {
                match prev_cmd {
                    Some(v) => cmd_key.set_value("", &v)?,
                    None => {
                        let _ = optional(cmd_key.remove_value(""))?;
                    }
                }
                match prev_delegate {
                    Some(v) => cmd_key.set_value(DELEGATE_EXECUTE, &v)?,
                    None => {
                        let _ = optional(cmd_key.remove_value(DELEGATE_EXECUTE))?;
                    }
                }
            }
        } else {
            let _ = optional(verb.remove_tree("command"))?;
        }
    }

    for meta in [OWNER, HAD_VERB_KEY, HAD_COMMAND_KEY, PREV_CMD, PREV_DELEGATE] {
        let _ = optional(verb.remove_value(meta))?;
    }

    let verb_is_empty = !had_verb
        && still_ours
        && verb.keys().is_ok_and(|mut k| k.next().is_none())
        && verb.values().is_ok_and(|mut v| v.next().is_none());
    drop(verb);
    if verb_is_empty {
        let _ = optional(shell.remove_tree(verb_name))?;
    }
    Ok(true)
}

fn prune_empty_key_if_empty(root: &Key, rel_path: &str) {
    let Ok(Some(key)) = optional(root.open(rel_path)) else {
        return;
    };
    let is_empty = key.keys().is_ok_and(|mut k| k.next().is_none())
        && key.values().is_ok_and(|mut v| v.next().is_none());
    drop(key);
    if is_empty {
        let _ = optional(root.remove_tree(rel_path));
    }
}

fn undo_folders(root: &Key) -> Result<bool> {
    let mut changed = false;
    let mut error = None;
    for class in DEFAULT_VERB_CLASSES {
        let result = (|| -> Result<()> {
            if optional(root.open(format!(r"{class}\{VERB}")))?.is_some()
                && undo_default_verb(&root.options().read().write().open(class)?)?
            {
                changed = true;
            }
            Ok(())
        })();
        if let Err(e) = result {
            error = Some(e);
        }
    }
    for (shell_path, verb_name) in FOLDER_COMMAND_OVERRIDES {
        match undo_command_override(root, shell_path, verb_name) {
            Ok(true) => changed = true,
            Ok(false) => {}
            Err(e) => error = Some(e),
        }
    }
    if changed {
        for parent in FOLDER_CLEANUP_PARENTS {
            prune_empty_key_if_empty(root, parent);
        }
    }
    error.map_or(Ok(changed), Err)
}

fn undo_clsid(root: &Key) -> Result<bool> {
    let mut changed = false;
    let mut error = None;
    for (shell_path, verb_name) in CLSID_COMMAND_OVERRIDES {
        match undo_command_override(root, shell_path, verb_name) {
            Ok(true) => changed = true,
            Ok(false) => {}
            Err(e) => error = Some(e),
        }
    }
    if changed {
        for parent in CLSID_CLEANUP_PARENTS {
            prune_empty_key_if_empty(root, parent);
        }
    }
    error.map_or(Ok(changed), Err)
}

fn undo_all(root: &Key) -> Result<bool> {
    let folders = undo_folders(root);
    let clsid = undo_clsid(root);
    match (folders, clsid) {
        (Ok(a), Ok(b)) => Ok(a || b),
        (Err(e), _) | (_, Err(e)) => Err(e),
    }
}

fn apply_folders(root: &Key, folder_cmd: &str) -> Result<()> {
    for class in DEFAULT_VERB_CLASSES {
        if let Err(e) = root
            .create(class)
            .and_then(|key| install_default_verb(&key, folder_cmd))
        {
            let _ = undo_folders(root);
            return Err(e);
        }
    }
    for (shell_path, verb_name) in FOLDER_COMMAND_OVERRIDES {
        if let Err(e) = install_command_override(root, shell_path, verb_name, folder_cmd) {
            let _ = undo_folders(root);
            return Err(e);
        }
    }
    Ok(())
}

fn apply_clsid(root: &Key, open_cmd: &str) -> Result<()> {
    for (shell_path, verb_name) in CLSID_COMMAND_OVERRIDES {
        if let Err(e) = install_command_override(root, shell_path, verb_name, open_cmd) {
            let _ = undo_clsid(root);
            return Err(e);
        }
    }
    Ok(())
}

#[cfg(test)]
fn apply(root: &Key, folder_cmd: &str, open_cmd: &str) -> Result<()> {
    apply_folders(root, folder_cmd)?;
    if let Err(e) = apply_clsid(root, open_cmd) {
        let _ = undo_all(root);
        return Err(e);
    }
    Ok(())
}

fn clsid_registered_for(open_cmd: &str) -> bool {
    CLSID_COMMAND_OVERRIDES.iter().all(|(shell_path, verb_name)| {
        CURRENT_USER
            .open(format!(r"{ROOT}\{shell_path}\{verb_name}\command"))
            .is_ok_and(|cmd_key| {
                cmd_key.get_string("").is_ok_and(|v| v == open_cmd)
                    && cmd_key
                        .get_string(DELEGATE_EXECUTE)
                        .is_ok_and(|v| v.is_empty())
            })
    })
}

pub fn registered() -> bool {
    let (Ok(folder_cmd), Ok(open_cmd)) = (folder_command(), open_command()) else {
        return false;
    };
    let default_verbs_ok = DEFAULT_VERB_CLASSES.iter().all(|class| {
        CURRENT_USER
            .open(format!(r"{ROOT}\{class}"))
            .is_ok_and(|key| {
                key.get_string("").is_ok_and(|value| value == VERB)
                    && key
                        .open(format!(r"{VERB}\command"))
                        .and_then(|k| k.get_string(""))
                        .is_ok_and(|v| v == folder_cmd)
            })
    });
    if !default_verbs_ok {
        return false;
    }
    let folders_ok = FOLDER_COMMAND_OVERRIDES.iter().all(|(shell_path, verb_name)| {
        CURRENT_USER
            .open(format!(r"{ROOT}\{shell_path}\{verb_name}\command"))
            .is_ok_and(|cmd_key| {
                cmd_key.get_string("").is_ok_and(|v| v == folder_cmd)
                    && cmd_key
                        .get_string(DELEGATE_EXECUTE)
                        .is_ok_and(|v| v.is_empty())
            })
    });
    folders_ok && clsid_registered_for(&open_cmd)
}

pub(super) fn any_registered() -> bool {
    if registered() {
        return true;
    }
    open_command().is_ok_and(|open_cmd| clsid_registered_for(&open_cmd))
}

pub(super) fn sync(folders: bool, explorer_clsid: bool) -> Result<()> {
    let _guard = CHANGE.lock().unwrap_or_else(|e| e.into_inner());
    change_split(folders, explorer_clsid)
}

fn change_split(folders: bool, explorer_clsid: bool) -> Result<()> {
    let mut changed = false;
    if folders || explorer_clsid {
        let root = CURRENT_USER.create(ROOT)?;
        if folders {
            apply_folders(&root, &folder_command()?)?;
            changed = true;
        } else if undo_folders(&root)? {
            changed = true;
        }
        if explorer_clsid {
            apply_clsid(&root, &open_command()?)?;
            changed = true;
        } else if undo_clsid(&root)? {
            changed = true;
        }
    } else if let Some(root) = optional(CURRENT_USER.open(ROOT))? {
        changed = undo_all(&root)?;
    }
    if changed {
        unsafe {
            SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
        }
    }
    Ok(())
}

pub(super) fn emergency_restore() {
    super::service::clear_flags_on_emergency_restore();
    // A panic hook can run on the same thread that was updating the registry.
    if let Ok(_guard) = CHANGE.try_lock() {
        let _ = change_split(false, false);
    }
}

pub fn restore() {
    if let Err(err) = sync(false, false) {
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
        let dir_shell = root.create(r"Directory\shell").unwrap();
        root.create(r"Drive\shell").unwrap();
        dir_shell.set_string("", "OtherManager").unwrap();

        // Pre-populate an existing Folder\shell\open\command with custom DelegateExecute to verify restore.
        let prev_folder_open = root.create(r"Folder\shell\open\command").unwrap();
        prev_folder_open
            .set_string("", r#""C:\Other\fm.exe" "%1""#)
            .unwrap();
        prev_folder_open
            .set_string(DELEGATE_EXECUTE, "{OLD-CLSID}")
            .unwrap();

        let folder_cmd = r#""C:\NanoDock\shell-app.exe" --nanofiles-folder "%1\.""#;
        let open_cmd = r#""C:\NanoDock\shell-app.exe" --nanofiles-open "%1""#;
        let folder_cmd_2 = r#""C:\NanoDock\shell-app.exe" --nanofiles-folder "%1\.""#;

        apply(&root, folder_cmd, open_cmd).unwrap();
        apply(&root, folder_cmd_2, open_cmd).unwrap();
        assert_eq!(dir_shell.get_string("").unwrap(), VERB);
        assert_eq!(
            root.open(r"Folder\shell").unwrap().get_string("").unwrap(),
            VERB
        );
        assert_eq!(
            root.open(r"Folder\shell\open\command")
                .unwrap()
                .get_string("")
                .unwrap(),
            folder_cmd_2
        );
        assert_eq!(
            root.open(r"Folder\shell\open\command")
                .unwrap()
                .get_string(DELEGATE_EXECUTE)
                .unwrap(),
            ""
        );
        assert_eq!(
            root.open(r"CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command")
                .unwrap()
                .get_string("")
                .unwrap(),
            open_cmd
        );
        assert_eq!(
            root.open(r"CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\open\command")
                .unwrap()
                .get_string("")
                .unwrap(),
            open_cmd
        );
        for extra_folder_key in [
            r"Folder\shell\opennewwindow\command",
            r"Folder\shell\opennewprocess\command",
            r"Folder\shell\opennewtab\command",
            r"Directory\shell\explore\command",
            r"Directory\shell\opennewwindow\command",
            r"Drive\shell\explore\command",
            r"Drive\shell\opennewwindow\command",
        ] {
            let k = root.open(extra_folder_key).unwrap();
            assert_eq!(k.get_string("").unwrap(), folder_cmd_2);
            assert_eq!(k.get_string(DELEGATE_EXECUTE).unwrap(), "");
        }

        undo_all(&root).unwrap();
        assert_eq!(dir_shell.get_string("").unwrap(), "OtherManager");
        assert!(
            optional(root.open(r"Folder\shell"))
                .unwrap()
                .and_then(|k| optional(k.get_value("")).unwrap())
                .is_none()
        );
        assert!(
            optional(root.open(r"Drive\shell"))
                .unwrap()
                .and_then(|k| optional(k.get_value("")).unwrap())
                .is_none()
        );
        assert_eq!(
            root.open(r"Folder\shell\open\command")
                .unwrap()
                .get_string("")
                .unwrap(),
            r#""C:\Other\fm.exe" "%1""#
        );
        assert_eq!(
            root.open(r"Folder\shell\open\command")
                .unwrap()
                .get_string(DELEGATE_EXECUTE)
                .unwrap(),
            "{OLD-CLSID}"
        );
        assert!(
            optional(root.open(r"CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}"))
                .unwrap()
                .is_none(),
            "CLSID override created by NanoDock must be completely pruned on restore"
        );
        assert!(
            optional(root.open(r"Folder\shell\opennewwindow"))
                .unwrap()
                .is_none(),
            "newly created Folder verbs must be pruned on restore"
        );

        // CLSID-only registration (Win+E takeover without default folder handler) must not touch
        // Directory/Drive/Folder verbs and must prune cleanly on undo_clsid.
        apply_clsid(&root, open_cmd).unwrap();
        assert_eq!(dir_shell.get_string("").unwrap(), "OtherManager");
        assert_eq!(
            root.open(r"CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\open\command")
                .unwrap()
                .get_string("")
                .unwrap(),
            open_cmd
        );
        undo_clsid(&root).unwrap();
        assert!(
            optional(root.open(r"CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}"))
                .unwrap()
                .is_none()
        );

        // User changes default handler later -> undo_all preserves the user's later choice.
        apply(&root, folder_cmd, open_cmd).unwrap();
        dir_shell.set_string("", "ChangedLater").unwrap();
        root.create(r"Folder\shell\open\command")
            .unwrap()
            .set_string("", r#""C:\ThirdParty\files.exe" "%1""#)
            .unwrap();
        undo_all(&root).unwrap();
        assert_eq!(dir_shell.get_string("").unwrap(), "ChangedLater");
        assert_eq!(
            root.open(r"Folder\shell\open\command")
                .unwrap()
                .get_string("")
                .unwrap(),
            r#""C:\ThirdParty\files.exe" "%1""#
        );

        // Foreign verb with our private name fails cleanly and rolls back.
        let drive_shell = root.create(r"Drive\shell").unwrap();
        drive_shell
            .create(VERB)
            .unwrap()
            .set_string("", "foreign")
            .unwrap();
        assert!(apply(&root, folder_cmd, open_cmd).is_err());
        assert_eq!(dir_shell.get_string("").unwrap(), "ChangedLater");
        assert_eq!(
            drive_shell.open(VERB).unwrap().get_string("").unwrap(),
            "foreign"
        );
        CURRENT_USER.remove_tree(path).unwrap();
    }
}
