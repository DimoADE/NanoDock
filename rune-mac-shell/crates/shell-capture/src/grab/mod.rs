pub mod capture;
pub mod dxgi;
pub mod gdi;
pub mod hdr;
pub mod uia;

pub use capture::{capture_all_monitors, capture_monitor_at_point};
pub use dxgi::{is_hdr_color_space, is_likely_black_frame};
pub use gdi::{GdiRegionCapturer, capture_rect_gdi};
pub use hdr::{aces_tonemap_channel, f16_to_f32, linear_to_srgb_u8, tonemap_rgba16f_to_rgba8};
pub use uia::{SnapWindowEntry, collect_window_uia_elements, resolve_snap_hierarchy};
