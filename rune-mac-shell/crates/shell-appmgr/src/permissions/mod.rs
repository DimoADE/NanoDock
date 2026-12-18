//! Privacy ConsentStore / AppxManifest auditor, per-app notification & Run-as-Admin controls,
//! and Windows Firewall outbound rule manager.

pub mod appx_manifest;
pub mod consent_store;
pub mod firewall;
pub mod notifications;
pub mod run_as_admin;

#[cfg(test)]
mod tests;

pub use appx_manifest::{parse_appx_manifest_capabilities, read_manifest_capabilities};
pub use consent_store::{
    decode_non_packaged_key, filetime_100ns_to_unix_secs, privacy_settings_uri,
    query_privacy_entries, set_uwp_privacy_consent,
};
pub use firewall::{build_firewall_rule_name, query_blocked_apps, set_app_firewall_block};
pub use notifications::{query_app_notification_settings, query_notification_privacy_entries};
pub use run_as_admin::{
    layers_value_has_run_as_admin, query_run_as_admin, set_run_as_admin, update_layers_value,
};
