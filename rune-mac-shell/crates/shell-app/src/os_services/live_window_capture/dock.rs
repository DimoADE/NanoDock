//! The capture worker owns WGC, its D3D11 context and the shared texture ring. Only a
//! client-sized GPU crop crosses into Rune, and the UI thread never waits for capture.

mod composite;
mod crop;
mod source;
mod stream;
mod wallpaper;
pub(crate) mod worker;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Target {
    hwnd: isize,
    pos: (i32, i32),
    size: (i32, i32),
    lens: [i32; 4],
    // Only a pre-sized canvas can have optional pixels outside the monitor.
    monitor_anchor: Option<[i32; 4]>,
    allow_screenshots: bool,
    active: bool,
}
