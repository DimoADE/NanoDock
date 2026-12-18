//! First-launch component onboarding wizard (`NanoDock Setup`): lets new users pick which
//! NanoDock ecosystem components to enable with real product screenshots/recordings from
//! `src/images`, followed by an animated blue artistic-typography welcome splash.

mod model;
mod view;
mod welcome;

pub use model::{
    ONBOARDING_SIZE_DIP, OnboardingCompleteCallback, OnboardingComponent, OnboardingPhase,
    OnboardingPreviewFrame, OnboardingSelection, OnboardingState, WELCOME_DURATION_SECS,
    onboarding_poll,
};
pub use view::onboarding_view;
