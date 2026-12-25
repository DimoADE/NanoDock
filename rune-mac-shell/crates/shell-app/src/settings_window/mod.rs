#[cfg(feature = "feat-widgets")]
mod gallery;
mod host;
#[cfg(feature = "feat-widgets")]
pub(crate) use host::window_key;
pub use host::{start_hotkey, window_spec};
#[cfg(feature = "feat-widgets")]
pub(crate) use gallery::gallery_spec;
