//! Contract #5: [`MinimizeArbitrator`] window minimize ownership arbitration.

use crate::command::FeatureId;

/// Origin of a window minimize request presented to [`MinimizeArbitrator`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MinimizeSource {
    /// User clicked the native or custom titlebar minimize button.
    TitlebarButton,
    /// User pressed a keyboard shortcut (e.g., Win+Down / Cmd+M).
    Shortcut,
    /// User clicked the active Dock icon to minimize.
    DockClick,
    /// Minimized via Windows taskbar / shell action.
    TaskbarAction,
    /// Intercepted from an external Win32 `WM_SYSCOMMAND` / event hook.
    ExternalMessage,
    /// Initiated programmatically by a shell feature.
    Programmatic,
}

/// Arbitration outcome produced by [`MinimizeArbitrator::claim_minimize`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MinimizeDecision {
    /// Arbitrator does not claim this minimize; continue to the next arbitrator or OS default.
    PassThrough,
    /// Arbitrator claims and will animate/handle this minimize on behalf of `owner`.
    ClaimedBy { owner: FeatureId },
    /// Arbitrator explicitly suppresses the minimize transition without performing a replacement.
    Suppress,
}

impl MinimizeDecision {
    /// Returns `true` when an arbitrator claimed the minimize transition.
    #[inline]
    #[must_use]
    pub const fn is_claimed(self) -> bool {
        matches!(self, Self::ClaimedBy { .. })
    }

    /// Returns `true` when the decision passes through to downstream handlers.
    #[inline]
    #[must_use]
    pub const fn is_pass_through(self) -> bool {
        matches!(self, Self::PassThrough)
    }
}

/// Microkernel contract arbitrating ownership of window minimize transitions (e.g., Stage Manager
/// vs. Genie minimize vs. standard Win32 minimize).
pub trait MinimizeArbitrator: Send + Sync {
    /// Evaluates whether this arbitrator claims or suppresses minimizing `hwnd`.
    fn claim_minimize(&self, hwnd: isize, source: MinimizeSource) -> MinimizeDecision;

    /// Returns `true` if `hwnd` is currently managed or tracked by this arbitrator.
    fn is_window_managed(&self, hwnd: isize) -> bool;
}
