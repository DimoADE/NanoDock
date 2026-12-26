mod gdi_decode;
mod lanczos_and_upscale;
mod square_normalizer;
mod types_and_scaling;

pub use gdi_decode::{bgra_to_premultiplied_rgba, decode_dual_bg_premultiplied_rgba};
pub use square_normalizer::{normalize_icon_to_square, normalize_icon_to_square_native};
pub(in crate::icons) use square_normalizer::with_native_icon_normalization;
pub use types_and_scaling::{
    DEFAULT_ICON_SIZE, DEFAULT_PLACEHOLDER_ICON_SIZE, DOCK_ICON_COMPACT_SIZE, DOCK_ICON_SIZE,
    IconRgba, SPOTLIGHT_ICON_SIZE, SQUIRCLE_EXPONENT, StraightIconRgba, WM_GETICON_TIMEOUT_MS,
    dock_icon_target_px, downscale_2x2_box_rgba, downscale_icon_rgba_fast, pad_rgba_to_square,
};

pub(in crate::icons) use gdi_decode::{
    hicon_to_rgba_dual_bg, read_hbitmap_bgra, read_hbitmap_bgra_with_bpp,
    shell_item_bgra_to_premultiplied_rgba,
};
pub(in crate::icons) use lanczos_and_upscale::{
    NORMALIZE_OPAQUE_ALPHA_THRESHOLD, PixelBBox, find_opaque_bbox,
};

#[cfg(test)]
pub(in crate::icons) use lanczos_and_upscale::{
    NORMALIZE_SMALL_GLYPH_MAX_PX, NORMALIZE_SQUIRCLE_BOX_PX, collapse_nearest_upscale,
};
