// The single actor outlives individual Dock surfaces. Each session snapshots
// these preferences when it opens, so live settings edits cannot distort a frame.
pub(super) static SCALE_EFFECT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static SPEED_PERCENT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(100);

pub(crate) fn apply_preferences(settings: &shell_win32::ShellSettings) {
    use std::sync::atomic::Ordering;
    SCALE_EFFECT.store(settings.minimize_effect == shell_win32::dock_store::MinimizeEffect::Scale, Ordering::Relaxed);
    SPEED_PERCENT.store(settings.minimize_speed_percent.max(1), Ordering::Relaxed);
}

pub(crate) fn animation_ms(base: u32) -> u32 {
    let speed = SPEED_PERCENT.load(std::sync::atomic::Ordering::Relaxed);
    let slow = if shell_compositor::current_pointer_modifiers().shift { 5 } else { 1 };
    (base.saturating_mul(100 * slow) / speed).clamp(80, 10_000)
}
