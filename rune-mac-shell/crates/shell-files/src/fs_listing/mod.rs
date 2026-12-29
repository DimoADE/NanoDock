//! Asynchronous Win32 directory listing, natural sorting, filtering, search, and folder sizing.

pub mod content_search;
pub mod dir_size_cache;
mod natural_sort;
pub mod query_dsl;
mod search;
pub mod smart_folders;
mod win32_enum;
pub mod win32_handle_enum;

pub use natural_sort::{
    CompiledFilter, build_expanded_tree, filter_entries, matches_filter, natural_cmp, sort_entries,
    wildcard_match,
};
pub use search::{
    FolderSizeResult, IndexSearchProvider, IndexedSearchResult, SearchOptions,
    calculate_folder_size, calculate_folder_size_async, search_archive_entries, search_directory,
    search_directory_async, search_directory_async_with_provider, search_directory_streaming,
    search_directory_with_provider, search_entries_in_memory, search_global_with_provider,
};
pub use win32_enum::{
    RawFindItem, enumerate_raw_dir, enumerate_raw_dir_stream, filetime_to_unix_secs,
    is_network_path, list_directory, list_directory_async,
};
pub use win32_handle_enum::{
    HANDLE_ENUM_BUFFER_BYTES, can_use_handle_enum, list_directory_handle,
    list_directory_progressive, sort_entries_adaptive,
};
