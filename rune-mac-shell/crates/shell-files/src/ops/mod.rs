//! High-speed streaming and Win32-accelerated file operations, cancellation/pause,
//! conflict policies, batch rename, hashing, folder comparison, fast recycle/purge, and undo.

mod batch_rename;
mod cancel;
mod fast_copy;
mod fast_purge;
mod fast_recycle;
mod hash_and_compare;
mod transfer;
mod undo;

pub use batch_rename::{
    apply_batch_rename, preview_batch_rename, validate_batch_rename_regex,
};
pub use cancel::{
    CancelToken, PauseFlag, create_directory, resolve_conflict_path, safe_rename,
    unique_keep_both_path, validate_file_name,
};
pub use fast_copy::{
    DiskConcurrencyPlan, SpeedMeter, TransferMediaKind, TransferRunOptions, fast_copy_items,
    probe_transfer_concurrency,
};
pub use fast_purge::fast_permanent_delete;
pub use fast_recycle::{
    FastRecycleFallback, RecycleInfoV2, can_use_fast_recycle, decode_recycle_info_v2,
    encode_recycle_info_v2, fast_recycle_item, fast_recycle_items, probe_fast_recycle_eligibility,
    restore_recycled_item,
};
pub use hash_and_compare::{
    HASH_BUFFER_SIZE, collect_properties_summary, compare_folders, compute_file_hash,
    verify_copied_file_bytes,
};
pub use transfer::{
    STREAM_BUFFER_SIZE, copy_items, copy_items_with_options, create_new_file, move_items,
    move_items_with_options, permanent_delete,
};
pub use undo::UndoStack;
