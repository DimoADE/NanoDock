//! Persistent `MinAnimateSuppressor` lifecycle holder for Stage Manager.
//!
//! While Stage Manager is enabled and motion is not reduced, Stage Manager exclusively owns
//! window minimize/restore animations. Holding a refcounted [`MinAnimateSuppressor`] across the
//! active session suppresses Windows native taskbar zoom (`ANIMATIONINFO.iMinAnimate = 0`)
//! before a user-initiated minimize button click even fires `EVENT_SYSTEM_MINIMIZESTART`,
//! eliminating dual-direction minimize animations while restoring the original OS setting
//! automatically on disable, `reduce_motion` toggle, service shutdown, or emergency exit.

use shell_win32::MinAnimateSuppressor;

/// Pure policy deciding whether Stage Manager should hold a persistent `MinAnimateSuppressor`
/// while managing desktop windows (`enabled && !reduce_motion`).
#[inline]
pub const fn should_hold_stage_min_animate_guard(enabled: bool, reduce_motion: bool) -> bool {
    enabled && !reduce_motion
}

/// Lifecycle holder for Stage Manager's persistent `MinAnimate` suppression guard.
///
/// Generic over guard type `G` (defaulting to [`MinAnimateSuppressor`] in production) so unit
/// tests can verify enable / disable / `reduce_motion` transitions against a mock
/// `MinAnimateState` without touching OS `SPI_SETANIMATION` state.
pub(super) struct StageMinAnimateHolder<G = MinAnimateSuppressor> {
    guard: Option<G>,
}

impl<G> Default for StageMinAnimateHolder<G> {
    fn default() -> Self {
        Self { guard: None }
    }
}

impl<G> StageMinAnimateHolder<G> {
    #[inline]
    #[cfg(test)]
    pub(super) fn is_active(&self) -> bool {
        self.guard.is_some()
    }

    /// Reconciles the held guard with `(enabled, reduce_motion)`, invoking `acquire` only on
    /// `false -> true` transitions and dropping the guard on `true -> false` transitions.
    /// Returns `true` when the held state actually changed.
    pub(super) fn sync_with(
        &mut self,
        enabled: bool,
        reduce_motion: bool,
        acquire: impl FnOnce() -> G,
    ) -> bool {
        let want = should_hold_stage_min_animate_guard(enabled, reduce_motion);
        match (want, self.guard.is_some()) {
            (true, false) => {
                self.guard = Some(acquire());
                true
            }
            (false, true) => {
                self.guard = None;
                true
            }
            _ => false,
        }
    }

    #[inline]
    pub(super) fn release(&mut self) {
        self.guard = None;
    }
}

impl StageMinAnimateHolder<MinAnimateSuppressor> {
    #[inline]
    pub(super) fn sync(&mut self, enabled: bool, reduce_motion: bool) -> bool {
        self.sync_with(enabled, reduce_motion, MinAnimateSuppressor::acquire)
    }
}
