//! Native Windows IOCP directory watcher with local/network isolation and coalesced
//! incremental delta updates (`FS-P1-02`).

mod debounce;
mod iocp;

pub use debounce::{DEFAULT_DEBOUNCE_MS, DebouncedDirWatcher, DeltaCallback, WatchCallback};
pub use iocp::{
    IocpWatchEvent, WatchChannel, classify_watch_channel, is_volume_plain_only,
    mark_volume_plain_only, parse_extended_notify_buffer, parse_plain_notify_buffer,
    volume_prefix_key,
};
