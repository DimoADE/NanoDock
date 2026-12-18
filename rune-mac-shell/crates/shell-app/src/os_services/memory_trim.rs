//! Safe, low-frequency idle working-set trimming.
//!
//! Hints the Windows Memory Manager (`SetProcessWorkingSetSizeEx(..., usize::MAX, usize::MAX, 0)`)
//! strictly when the shell is settled and completely idle:
//! 1. Once ~15 seconds after startup settles (when no overlay or drag is active), and
//! 2. At most once after all overlays (`popover`, `spotlight`, `apps_launcher`, `settings`, etc.)
//!    close and remain continuously idle for >= 60 seconds, with a strict >= 120s cooldown.
//!
//! Never invoked on hot close/hide paths or during active animations, drag, or open popovers.

use windows::Win32::System::Memory::{
    SETPROCESSWORKINGSETSIZEEX_FLAGS, SetProcessWorkingSetSizeEx,
};
use windows::Win32::System::Threading::GetCurrentProcess;

/// Seconds after startup before the one-shot post-startup working-set trim may run.
pub const STARTUP_TRIM_SETTLE_SECS: u64 = 15;

/// Continuous idle seconds after all overlays close before an idle working-set trim may run.
pub const OVERLAY_IDLE_TRIM_SECS: u64 = 60;

/// Minimum cooldown (seconds) enforced between any two working-set trims.
pub const WORKING_SET_TRIM_COOLDOWN_SECS: u64 = 120;

/// Releases cold standby pages from the current process's working set without capping active growth.
pub fn trim_idle_working_set() -> bool {
    // SAFETY: `GetCurrentProcess()` returns the pseudo-handle for the current process, and passing
    // `(usize::MAX, usize::MAX, 0)` asks Windows to trim unused pages without setting hard limits.
    unsafe {
        SetProcessWorkingSetSizeEx(
            GetCurrentProcess(),
            usize::MAX,
            usize::MAX,
            SETPROCESSWORKINGSETSIZEEX_FLAGS(0),
        )
        .is_ok()
    }
}

/// Deterministic 1 Hz state machine governing low-frequency idle working-set trims.
#[derive(Debug, Default)]
pub struct IdleWorkingSetTrimPolicy {
    startup_trim_done: bool,
    overlay_dirty_since_last_trim: bool,
    idle_since_tick: Option<u64>,
    last_trim_tick: Option<u64>,
}

impl IdleWorkingSetTrimPolicy {
    pub const fn new() -> Self {
        Self {
            startup_trim_done: false,
            overlay_dirty_since_last_trim: false,
            idle_since_tick: None,
            last_trim_tick: None,
        }
    }

    /// Evaluates one 1 Hz tick at monotonic `tick_secs`.
    ///
    /// - `overlay_open`: `true` while any popover, Spotlight, Apps Launcher, Settings, Gallery,
    ///   or Add-Apps overlay is open.
    /// - `interaction_active`: `true` while Dock drag or fullscreen/active transition is underway.
    ///
    /// Returns `true` strictly when a working-set trim should execute on this tick.
    pub fn should_trim_on_tick(
        &mut self,
        tick_secs: u64,
        overlay_open: bool,
        interaction_active: bool,
    ) -> bool {
        if overlay_open {
            self.overlay_dirty_since_last_trim = true;
            self.idle_since_tick = None;
            return false;
        }
        if interaction_active {
            self.idle_since_tick = None;
            return false;
        }

        let idle_start = *self.idle_since_tick.get_or_insert(tick_secs);

        if let Some(prev) = self.last_trim_tick
            && tick_secs.saturating_sub(prev) < WORKING_SET_TRIM_COOLDOWN_SECS
        {
            return false;
        }

        if !self.startup_trim_done {
            if tick_secs >= STARTUP_TRIM_SETTLE_SECS {
                self.startup_trim_done = true;
                self.overlay_dirty_since_last_trim = false;
                self.last_trim_tick = Some(tick_secs);
                return true;
            }
            return false;
        }

        if self.overlay_dirty_since_last_trim
            && tick_secs.saturating_sub(idle_start) >= OVERLAY_IDLE_TRIM_SECS
        {
            self.overlay_dirty_since_last_trim = false;
            self.last_trim_tick = Some(tick_secs);
            return true;
        }

        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_trim_waits_for_settle_and_never_runs_while_overlay_open() {
        let mut policy = IdleWorkingSetTrimPolicy::new();
        for t in 0..STARTUP_TRIM_SETTLE_SECS {
            assert!(!policy.should_trim_on_tick(t, false, false));
        }
        // Still deferred if an overlay or drag is active at t=15.
        assert!(!policy.should_trim_on_tick(15, true, false));
        assert!(!policy.should_trim_on_tick(16, false, true));
        // Runs once as soon as both are idle.
        assert!(policy.should_trim_on_tick(17, false, false));
        // Does not repeat without another overlay cycle.
        for t in 18..500 {
            assert!(!policy.should_trim_on_tick(t, false, false));
        }
    }

    #[test]
    fn post_overlay_trim_waits_60s_idle_and_honors_120s_cooldown() {
        let mut policy = IdleWorkingSetTrimPolicy::new();
        assert!(policy.should_trim_on_tick(15, false, false));

        // Overlay opens at t=20 and closes at t=25 -> idle reaches 60s at t=85,
        // but 120s cooldown from t=15 holds until t=135.
        assert!(!policy.should_trim_on_tick(20, true, false));
        for t in 25..135 {
            assert!(
                !policy.should_trim_on_tick(t, false, false),
                "must respect 120s cooldown at t={t}"
            );
        }
        assert!(policy.should_trim_on_tick(135, false, false));

        // Another overlay opens at t=250, closes at t=260, reopens at t=300 (resets 60s idle clock),
        // closes at t=305 -> must not trim until t=365 (60s continuous idle AND >=120s since t=135).
        assert!(!policy.should_trim_on_tick(250, true, false));
        for t in 260..300 {
            assert!(!policy.should_trim_on_tick(t, false, false));
        }
        assert!(!policy.should_trim_on_tick(300, true, false));
        for t in 305..365 {
            assert!(
                !policy.should_trim_on_tick(t, false, false),
                "idle timer must reset after reopen; premature trim at t={t}"
            );
        }
        assert!(policy.should_trim_on_tick(365, false, false));
        assert!(!policy.should_trim_on_tick(366, false, false));
    }
}
