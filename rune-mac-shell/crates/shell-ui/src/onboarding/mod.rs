//! Borderless first-launch welcome splash (`Hello Nano's World`) and shared 7-component
//! selection model used by the Settings "组件管理" page.

mod model;
mod view;
mod welcome;

pub use model::{
    ONBOARDING_SIZE_DIP, OnboardingComponent, OnboardingSelection, OnboardingState,
    WELCOME_DURATION_SECS, WelcomeFinishCallback, onboarding_poll,
};
pub use view::onboarding_view;
