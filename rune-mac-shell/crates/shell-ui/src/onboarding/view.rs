//! Pure borderless, containerless declarative view for the first-launch `Hello Nano's World`
//! welcome splash. Renders directly over transparent screen space with no window frame or card.

use rune::{Cx, El, Key, KeyEvent, Tx};

use super::model::OnboardingState;
use super::welcome::build_welcome_view;

/// Declarative Rune view for the borderless `Hello Nano's World` welcome splash.
pub fn onboarding_view(s: &OnboardingState, _cx: &mut Cx<OnboardingState>) -> El {
    build_welcome_view(s)
        .focusable(true)
        .no_focus_ring()
        .on_key_preview(
            |st: &mut OnboardingState, ev: &KeyEvent, tx: &mut Tx| match ev.key {
                Key::Escape | Key::Enter => {
                    st.finish_once();
                    tx.close_window();
                    true
                }
                _ => false,
            },
        )
}
