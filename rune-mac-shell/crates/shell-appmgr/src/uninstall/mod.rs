//! Safe uninstall runner, Restart Manager lock detection, two-stage leftover scanner, and reversible quarantine.

mod leftovers;
mod lock_check;
pub(crate) mod path_guard;
mod quarantine;
mod reg_backup;
mod runner;
#[cfg(test)]
mod tests;

pub use leftovers::{
    LeftoverCandidate, classify_leftover_candidates, scan_leftovers, score_leftover_candidate,
};
pub use path_guard::is_protected_system_path;
pub use lock_check::{
    LockingProcess, detect_locking_processes, detect_locking_processes_in_dir,
};
pub use quarantine::{
    DEFAULT_QUARANTINE_RETENTION_DAYS, default_quarantine_root, empty_quarantine,
    empty_quarantine_in, list_quarantine_batches, list_quarantine_batches_in,
    prune_expired_batches, prune_expired_batches_in, purge_quarantine_batch,
    purge_quarantine_batch_in, quarantine_items, quarantine_items_in, restore_quarantine_batch,
    restore_quarantine_batch_in,
};
pub use reg_backup::{
    RegistryHive, decode_reg_utf16le_bom, delete_registry_key_safely, encode_reg_utf16le_bom,
    export_registry_keys_to_reg_file, format_reg_value_line, is_protected_registry_path,
    parse_registry_path, restore_reg_backup_file, restore_reg_backup_text,
};
pub use runner::{
    UninstallInvocation, prepare_uninstall_plan, resolve_uninstall_invocation,
    run_standard_uninstall,
};
