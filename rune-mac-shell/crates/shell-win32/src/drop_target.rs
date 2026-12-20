//! Native Win32 OLE `IDropTarget` for Dock and NanoFiles windows, safe outbound `CF_HDROP`
//! `DoDragDrop`, UWP `IApplicationActivationManager` file-launch routing, and Recycle Bin
//! `SHFileOperationW(FO_DELETE, FOF_ALLOWUNDO)`.

mod clipboard_files;
mod dock_inbound;
mod drag_ghost;
mod files_inbound;
mod outbound;
mod shell_ops;
mod virtual_files;

#[cfg(test)]
mod tests;

pub use clipboard_files::{
    clear_clipboard_if_sequence, read_clipboard_file_paths, read_clipboard_file_transfer,
    write_clipboard_file_paths,
};
pub use drag_ghost::{DragGhostBitmap, render_compact_drag_ghost_pill};
pub use dock_inbound::{
    DropTargetEvent, DropTargetHandler, DropZoneEffect, DroppedPin, OleDropTargetGuard,
    OleThreadGuard, resolve_dropped_pin,
};
pub use files_inbound::{
    DropKeyState, FilesDropEffect, FilesDropEvent, FilesDropHandler, register_files_drop_target,
};
pub use outbound::{
    OutboundDragResult, build_hdrop_payload_bytes, create_file_list_data_object,
    start_file_drag_drop,
};
pub use shell_ops::{format_double_null_file_list, open_files_with_target, recycle_files};

#[cfg(test)]
use clipboard_files::parse_existing_file_paths_from_text;
#[cfg(test)]
use dock_inbound::{DockOleDropTarget, extract_dropped_files};
#[cfg(test)]
use files_inbound::{
    FilesOleDropTarget, extract_files_drop_paths, has_files_drop_data,
    resolve_drop_completion_effect, resolve_hover_dropeffect,
};
#[cfg(test)]
use shell_ops::resolve_packaged_aumid;
