//! Headless widget audit & fault-simulation CLI facade (`--widget-audit <inspect|matrix|sim>`).
//!
//! Full offscreen GPU inspection & simulation runner lives in `audit_cli_dev` and is gated behind
//! `#[cfg(any(test, feature = "dev-tooling"))]` so Release builds exclude headless audit tooling.

#[cfg(any(test, feature = "dev-tooling"))]
pub use super::audit_cli_dev::run_widget_audit_cli;

/// Stub entrypoint when `dev-tooling` is disabled in Release builds.
#[cfg(not(any(test, feature = "dev-tooling")))]
pub fn run_widget_audit_cli(_args: &[String]) -> i32 {
    eprintln!(
        "[feat-widgets] `--widget-audit` requires the `dev-tooling` feature (disabled in this build)."
    );
    1
}
