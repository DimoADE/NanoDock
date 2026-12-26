//! Out-of-process standalone tool launcher & single-instance named-pipe activator (Phase 3).
//!
//! Dispatches standalone on-demand tools (`Files`, `Archive`, `Sysmon`, `AppMgr`, `Search`,
//! `Shot`) to sibling `nanodock-tools.exe` when present and enabled, or returns `false` so the
//! caller seamlessly falls back to the in-process feature crate (or native OS fallback in
//! `shell-only` / `lite` builds).

use std::fs::OpenOptions;
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, Weak};

use nano_shell_api::{
    NANODOCK_TOOLS_EXE_NAME, OUT_OF_PROCESS_TOOLS_ENV, OutOfProcessMode, OutOfProcessToolKind,
    ToolLaunchRequest,
};

use crate::state::ShellRuntime;

/// Win32 process creation flag suppressing console window allocation for child GUI helpers.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static ACTIVE_SHELL_RUNTIME: Mutex<Option<Weak<ShellRuntime>>> = Mutex::new(None);

/// Records the active [`ShellRuntime`] via a non-owning [`Weak`] handle so feature bridges whose
/// public entry points do not accept `&ShellRuntime` can still construct themed/localized
/// [`ToolLaunchRequest`] payloads and honor `runtime.is_headless`.
pub(crate) fn bind_shell_runtime(runtime: &Arc<ShellRuntime>) {
    if let Ok(mut slot) = ACTIVE_SHELL_RUNTIME.lock() {
        *slot = Some(Arc::downgrade(runtime));
    }
}

/// Releases the cached [`Weak<ShellRuntime>`] on shell teardown.
pub(crate) fn clear_shell_runtime() {
    if let Ok(mut slot) = ACTIVE_SHELL_RUNTIME.lock() {
        slot.take();
    }
}

fn active_shell_runtime() -> Option<Arc<ShellRuntime>> {
    ACTIVE_SHELL_RUNTIME
        .lock()
        .ok()
        .and_then(|slot| slot.as_ref().and_then(Weak::upgrade))
}

/// Checks whether a sibling [`NANODOCK_TOOLS_EXE_NAME`] exists beside `current_exe`.
#[must_use]
pub fn resolve_tools_exe_path(current_exe: Option<&Path>) -> Option<PathBuf> {
    let candidate = current_exe?.parent()?.join(NANODOCK_TOOLS_EXE_NAME);
    candidate.is_file().then_some(candidate)
}

fn sanitize_session_tag(raw: Option<&str>) -> String {
    let cleaned: String = raw
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(48)
        .collect();
    if cleaned.is_empty() {
        "default".to_owned()
    } else {
        cleaned
    }
}

/// Returns a deterministic per-user/session tag shared between the resident shell and
/// `nanodock-tools.exe` so both sides target the same activation named pipe.
#[must_use]
pub fn current_session_tag() -> String {
    sanitize_session_tag(std::env::var("USERNAME").ok().as_deref())
}

/// Builds a [`ToolLaunchRequest`] populated with parent PID, session tag, live theme,
/// Reduce Transparency, and active UI locale from `runtime`.
#[must_use]
pub fn build_runtime_request(
    runtime: &ShellRuntime,
    tool: OutOfProcessToolKind,
) -> ToolLaunchRequest {
    let mut req = ToolLaunchRequest::new(tool);
    req.parent_pid = Some(std::process::id());
    req.session_tag = Some(current_session_tag());
    req.dark_theme = Some(runtime.effective_dark_theme());
    req.reduce_transparency = Some(runtime.effective_reduce_transparency());
    req.locale = Some(runtime.locale().code().to_owned());
    req
}

/// Attempts to focus/activate an already-running `nanodock-tools.exe` instance for `req.tool`
/// over its deterministic Windows named pipe without using any `unsafe` code.
#[must_use]
pub fn try_focus_running_tool(req: &ToolLaunchRequest) -> bool {
    let fallback_tag;
    let tag = match req.session_tag.as_deref() {
        Some(t) if !t.is_empty() => t,
        _ => {
            fallback_tag = current_session_tag();
            fallback_tag.as_str()
        }
    };
    let pipe_name = req.tool.pipe_name(tag);
    let Ok(mut pipe) = OpenOptions::new().read(true).write(true).open(&pipe_name) else {
        return false;
    };
    let line = format!("{}\n", req.encode_ipc_line());
    if pipe
        .write_all(line.as_bytes())
        .and_then(|()| pipe.flush())
        .is_err()
    {
        return false;
    }
    let mut ack = [0u8; 2];
    let _ = std::io::Read::read(&mut pipe, &mut ack);
    true
}

/// Attempts to focus or spawn `nanodock-tools.exe` for `req`, honoring `NANODOCK_OUT_OF_PROCESS_TOOLS`,
/// sibling binary presence, and the `runtime.is_headless` guard.
///
/// Returns `true` if handled out-of-process, or `false` to fall back in-process.
#[must_use]
pub fn try_launch_out_of_process(runtime: &ShellRuntime, req: &ToolLaunchRequest) -> bool {
    let mode = OutOfProcessMode::parse_env_value(
        std::env::var(OUT_OF_PROCESS_TOOLS_ENV).ok().as_deref(),
    );
    let tools_exe = resolve_tools_exe_path(std::env::current_exe().ok().as_deref());
    if !mode.should_spawn_external(tools_exe.is_some(), runtime.is_headless) {
        return false;
    }
    if try_focus_running_tool(req) {
        return true;
    }
    let Some(exe) = tools_exe else {
        return false;
    };
    match Command::new(&exe)
        .args(req.to_cli_args())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
    {
        Ok(_) => true,
        Err(err) => {
            shell_win32::log_warn(format!(
                "[tool_launcher] failed to spawn {} for tool `{}`: {err}",
                exe.display(),
                req.tool.as_cli_name()
            ));
            false
        }
    }
}

/// Convenience wrapper for feature bridges: builds a request against the active bound
/// [`ShellRuntime`], applies `configure`, and dispatches via [`try_launch_out_of_process`].
#[must_use]
pub(crate) fn try_launch_for_active_runtime(
    tool: OutOfProcessToolKind,
    configure: impl FnOnce(&mut ToolLaunchRequest),
) -> bool {
    let Some(runtime) = active_shell_runtime() else {
        return false;
    };
    let mut req = build_runtime_request(&runtime, tool);
    configure(&mut req);
    try_launch_out_of_process(&runtime, &req)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::Arc;

    use nano_shell_api::{
        NANODOCK_TOOLS_EXE_NAME, OutOfProcessMode, OutOfProcessToolKind, ToolLaunchRequest,
    };
    use shell_ui::{DockState, MenuBarState, PopoverState, SpotlightState, UiLocale};
    use shell_win32::{MonitorMetrics, PinStore, ShellSettingsStore};

    use super::{
        build_runtime_request, resolve_tools_exe_path, sanitize_session_tag,
        try_focus_running_tool, try_launch_out_of_process,
    };
    use crate::state::{ShellRuntime, UiIconStore};

    fn build_headless_runtime(tag: &str) -> (ShellRuntime, Vec<PathBuf>) {
        let base = std::env::temp_dir().join(format!(
            "nanodock_tool_launcher_{tag}_{}",
            std::process::id()
        ));
        let pin_path = base.with_extension("pins.json");
        let settings_path = base.with_extension("settings.json");
        let _ = fs::remove_file(&pin_path);
        let _ = fs::remove_file(&settings_path);
        let layout = crate::layout::compute_shell_layout_from_metrics(MonitorMetrics::from_raw(
            0, 0, 1920, 1080, 96,
        ));
        let mb = rune::App::new(rune::AppSpec::new(
            "MB",
            layout.menubar_size_dip,
            MenuBarState::default,
            shell_ui::menubar_view,
        ));
        let dock = rune::App::new(rune::AppSpec::new(
            "Dock",
            layout.dock_size_dip,
            DockState::default,
            shell_ui::dock_view,
        ));
        let pop = rune::App::new(rune::AppSpec::new(
            "Pop",
            (320.0, 240.0),
            PopoverState::default,
            shell_ui::popover_view,
        ));
        let spot = rune::App::new(rune::AppSpec::new(
            "Spot",
            (640.0, 64.0),
            SpotlightState::default,
            shell_ui::spotlight_view,
        ));
        let runtime = ShellRuntime::new(
            layout,
            true,
            Arc::new(UiIconStore::default()),
            mb.handle(),
            dock.handle(),
            pop.handle(),
            spot.handle(),
            Vec::new(),
            PinStore::load_or_seed_at(pin_path.clone(), Vec::new),
            ShellSettingsStore::load_or_default_at(settings_path.clone()),
            UiLocale::EnUs,
            true,
            None,
        );
        (runtime, vec![pin_path, settings_path])
    }

    #[test]
    fn resolve_tools_exe_path_finds_sibling_only_when_present() {
        let dir = std::env::temp_dir().join(format!(
            "nanodock_tools_resolve_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");

        let shell_exe = dir.join("nanodock-app.exe");
        fs::write(&shell_exe, b"stub").expect("write stub shell exe");
        assert_eq!(resolve_tools_exe_path(None), None);
        assert_eq!(resolve_tools_exe_path(Some(&shell_exe)), None);

        let tools_exe = dir.join(NANODOCK_TOOLS_EXE_NAME);
        fs::write(&tools_exe, b"stub").expect("write stub tools exe");
        assert_eq!(resolve_tools_exe_path(Some(&shell_exe)), Some(tools_exe));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn headless_mode_always_suppresses_external_spawning() {
        for mode in [
            OutOfProcessMode::Auto,
            OutOfProcessMode::ForceOutOfProcess,
            OutOfProcessMode::ForceInProcess,
        ] {
            assert!(!mode.should_spawn_external(true, true));
            assert!(!mode.should_spawn_external(false, true));
        }

        let (runtime, cleanup) = build_headless_runtime("headless_guard");
        let req = build_runtime_request(&runtime, OutOfProcessToolKind::Files);
        assert!(!try_launch_out_of_process(&runtime, &req));
        for p in cleanup {
            let _ = fs::remove_file(p);
        }
    }

    #[test]
    fn build_runtime_request_populates_fields_and_round_trips_cli_args() {
        let (runtime, cleanup) = build_headless_runtime("roundtrip");
        let mut req = build_runtime_request(&runtime, OutOfProcessToolKind::Sysmon);
        req.tab_index = Some(3);
        req.initial_path = Some(r"C:\Projects\NanoDock".to_owned());
        req.query = Some("explorer".to_owned());
        req.shot_action = Some("capture".to_owned());

        assert_eq!(req.tool, OutOfProcessToolKind::Sysmon);
        assert_eq!(req.parent_pid, Some(std::process::id()));
        assert!(req.session_tag.as_deref().is_some_and(|s| !s.is_empty()));
        assert_eq!(req.dark_theme, Some(runtime.effective_dark_theme()));
        assert_eq!(
            req.reduce_transparency,
            Some(runtime.effective_reduce_transparency())
        );
        assert_eq!(req.locale.as_deref(), Some("en-US"));

        let args = req.to_cli_args();
        let parsed = ToolLaunchRequest::from_cli_args(&args).expect("parse cli args");
        assert_eq!(parsed, req);

        let wire = req.encode_ipc_line();
        let decoded = ToolLaunchRequest::decode_ipc_line(&wire).expect("decode ipc line");
        assert_eq!(decoded, req);

        for p in cleanup {
            let _ = fs::remove_file(p);
        }
    }

    #[test]
    fn sanitize_session_tag_and_missing_pipe_behave_safely() {
        assert_eq!(sanitize_session_tag(None), "default");
        assert_eq!(sanitize_session_tag(Some("///:::")), "default");
        assert_eq!(sanitize_session_tag(Some("Alice_01-dev!")), "Alice_01-dev");

        let mut req = ToolLaunchRequest::new(OutOfProcessToolKind::Archive);
        req.session_tag = Some(format!("nonexistent_test_{}", std::process::id()));
        assert!(!try_focus_running_tool(&req));
    }
}
