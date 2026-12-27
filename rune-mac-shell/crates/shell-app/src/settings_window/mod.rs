#[cfg(feature = "feat-widgets")]
pub(crate) mod gallery;
mod host;
#[cfg(feature = "feat-widgets")]
pub(crate) mod widget_settings_host;
#[cfg(feature = "feat-widgets")]
pub(crate) use host::window_key;
pub use host::{clear_settings_window_hook, open_settings_window_now, start_hotkey, window_spec};
#[cfg(feature = "feat-widgets")]
pub(crate) use gallery::gallery_spec;
#[cfg(feature = "feat-widgets")]
pub(crate) use widget_settings_host::widget_settings_spec;
