/// Reserved `El::effect` mark for [`super::MacosOpticalElExt::liquid_glass`].
pub const MARK_LIQUID_GLASS: u32 = 0xFF27_0001;
/// Reserved `El::effect` mark for [`super::MacosOpticalElExt::progressive_blur`].
pub const MARK_PROGRESSIVE_BLUR: u32 = 0xFF27_0002;
/// Reserved `El::effect` mark for [`super::MacosOpticalElExt::vibrant_blend`] and
/// [`super::ProgressiveBlurMode::VibrantBlend`].
pub const MARK_VIBRANT_BLEND: u32 = 0xFF27_0003;
/// Reserved `El::effect` mark for [`super::MacosOpticalElExt::conic_wheel`].
pub const MARK_CONIC_WHEEL: u32 = 0xFF27_0004;
/// Reserved `El::effect` mark for [`super::MacosOpticalElExt::squircle_icon`].
pub const MARK_SQUIRCLE_ICON: u32 = 0xFF27_0005;
/// Reserved `El::effect` mark for [`super::MacosOpticalElExt::analytic_dot`].
pub const MARK_ANALYTIC_DOT: u32 = 0xFF27_0006;
/// Reserved `El::effect` mark for [`super::MacosOpticalElExt::liquid_bridge`].
pub const MARK_LIQUID_BRIDGE: u32 = 0xFF27_0007;

pub(crate) const BACKDROP_BLUR_WGSL: &str = include_str!("../../shaders/backdrop_blur.wgsl");

const LIQUID_GLASS_WGSL: &str = concat!(
    include_str!("../../shaders/clip.wgsl"),
    "\n",
    include_str!("../../shaders/liquid_glass.wgsl"),
);
const PROGRESSIVE_BLUR_WGSL: &str = concat!(
    include_str!("../../shaders/clip.wgsl"),
    "\n",
    include_str!("../../shaders/progressive_blur.wgsl"),
);
const CONIC_WHEEL_WGSL: &str = concat!(
    include_str!("../../shaders/clip.wgsl"),
    "\n",
    include_str!("../../shaders/conic_wheel.wgsl"),
);
const SQUIRCLE_ICON_WGSL: &str = concat!(
    include_str!("../../shaders/clip.wgsl"),
    "\n",
    include_str!("../../shaders/squircle_icon.wgsl"),
);
const ANALYTIC_DOT_WGSL: &str = concat!(
    include_str!("../../shaders/clip.wgsl"),
    "\n",
    include_str!("../../shaders/analytic_dot.wgsl"),
);
const LIQUID_BRIDGE_WGSL: &str = concat!(
    include_str!("../../shaders/clip.wgsl"),
    "\n",
    include_str!("../../shaders/liquid_bridge.wgsl"),
);

/// Returns `true` when `mark` is one of this crate's reserved macOS 27 effect marks.
#[inline]
pub const fn is_optical_effect_mark(mark: u32) -> bool {
    mark >= MARK_LIQUID_GLASS && mark <= MARK_LIQUID_BRIDGE
}

#[inline]
pub(crate) const fn liquid_glass_wgsl() -> &'static str {
    LIQUID_GLASS_WGSL
}

#[inline]
pub(crate) const fn progressive_blur_wgsl() -> &'static str {
    PROGRESSIVE_BLUR_WGSL
}

#[inline]
pub(crate) const fn conic_wheel_wgsl() -> &'static str {
    CONIC_WHEEL_WGSL
}

#[inline]
pub(crate) const fn squircle_icon_wgsl() -> &'static str {
    SQUIRCLE_ICON_WGSL
}

#[inline]
pub(crate) const fn analytic_dot_wgsl() -> &'static str {
    ANALYTIC_DOT_WGSL
}

#[inline]
pub(crate) const fn liquid_bridge_wgsl() -> &'static str {
    LIQUID_BRIDGE_WGSL
}
