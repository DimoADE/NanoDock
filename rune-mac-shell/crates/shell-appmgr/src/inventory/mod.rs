//! Multi-source application inventory scanner (Registry, MSI, AppX, Portable) and deduplicator.

pub mod appx;
pub mod dedup;
pub mod portable;
pub mod registry;
pub mod scanner;

#[cfg(test)]
mod tests;

pub use appx::{ParsedAppxIdentity, parse_appx_package_full_name, scan_appx_packages};
pub use dedup::{deduplicate_apps, filter_apps, normalize_app_key, sort_apps};
pub use portable::scan_portable_apps;
pub use registry::{ParsedUninstallCommand, parse_uninstall_command_line, scan_registry_apps};
pub use scanner::{discover_app_data_paths, scan_installed_apps};
