//! Top-level tool runner dispatch routing [`OutOfProcessToolKind`] to its standalone Rune host.

use std::sync::mpsc::Receiver;

use nano_shell_api::{OutOfProcessToolKind, ToolLaunchRequest};

use super::shared::StandaloneToolEnv;
use super::{appmgr, archive, capture, files, search, sysmon};

/// Launches the requested standalone tool window, hooks its named-pipe activation receiver, and
/// returns the process exit code after all tool windows close.
pub(crate) fn run_tool(req: ToolLaunchRequest, rx: Receiver<ToolLaunchRequest>) -> i32 {
    let env = StandaloneToolEnv::load(&req);
    let gpu_pref = match env.renderer_pref() {
        1 => rune::wgpu::PowerPreference::HighPerformance,
        _ => rune::wgpu::PowerPreference::None,
    };
    rune::set_gpu_power_preference(gpu_pref);

    match req.tool {
        OutOfProcessToolKind::Files => files::run(env, req, rx),
        OutOfProcessToolKind::Archive => archive::run(env, req, rx),
        OutOfProcessToolKind::Sysmon => sysmon::run(env, req, rx),
        OutOfProcessToolKind::AppMgr => appmgr::run(env, req, rx),
        OutOfProcessToolKind::Search => search::run(env, req, rx),
        OutOfProcessToolKind::Shot => capture::run(env, req, rx),
    }
}
