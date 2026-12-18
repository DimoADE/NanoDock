//! Local DPAPI encrypted password vault for NanoArchive.

pub mod dpapi_vault;

pub use dpapi_vault::{DpapiPasswordVault, VaultEntry, default_vault_path};
