//! Built-in GitHub Releases auto-updater and Liquid Glass update reminder service.

pub(crate) mod client;
pub(crate) mod installer;
pub(crate) mod model;
pub(crate) mod prompt_window;
pub(crate) mod service;

#[cfg(test)]
mod tests;

pub(crate) use prompt_window::window_spec as update_prompt_window_spec;
pub use service::{
    check_for_updates_manual, download_and_install_update, open_release_page,
    skip_available_version, start_background_updater,
};
