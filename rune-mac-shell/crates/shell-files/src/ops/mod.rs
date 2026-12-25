//! High-speed streaming file operations, cancellation, conflict policies, batch rename, and undo.

mod batch_rename;
mod cancel;
mod transfer;
mod undo;

pub use batch_rename::{apply_batch_rename, preview_batch_rename};
pub use cancel::{
    CancelToken, create_directory, resolve_conflict_path, safe_rename, unique_keep_both_path,
    validate_file_name,
};
pub use transfer::{
    STREAM_BUFFER_SIZE, copy_items, create_new_file, move_items, permanent_delete,
};
pub use undo::UndoStack;
