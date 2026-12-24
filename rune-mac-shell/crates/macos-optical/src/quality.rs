//! Optical quality tier detection and GPU-budget tuning (`Full` vs `IntegratedGpu`).

use rune::wgpu;

/// Shader flag injected into `LiquidGlassUniform.viewport_flags.w` when running under
/// [`OpticalQualityTier::IntegratedGpu`] to trade heavy multi-tap bezel refraction kernels for
/// lightweight single-tap / 3-tap sampling.
pub const OPTICAL_FLAG_LOW_COST_IGPU: u32 = 16384;

/// Runtime optical rendering quality tier for `macos-optical`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OpticalQualityTier {
    /// Full optical quality (discrete GPUs): 16-bit float blur pyramid and multi-tap bezel kernels.
    Full,
    /// Bandwidth- and ALU-conscious tier for integrated, virtual, or software GPUs:
    /// 8-bit `Rgba8Unorm` blur pyramid (half memory bandwidth), one fewer blur mip cap, and
    /// lightweight bezel refraction (`OPTICAL_FLAG_LOW_COST_IGPU`).
    IntegratedGpu,
}

impl OpticalQualityTier {
    /// Texture format used for dual-filter blur pyramid attachments under this tier.
    #[inline]
    pub(crate) const fn pyramid_format(self) -> wgpu::TextureFormat {
        match self {
            Self::Full => wgpu::TextureFormat::Rgba16Float,
            Self::IntegratedGpu => wgpu::TextureFormat::Rgba8Unorm,
        }
    }

    /// Maximum pyramid mip level index allowed under this tier.
    #[inline]
    pub(crate) const fn max_pyramid_top_level(self) -> usize {
        match self {
            Self::Full => crate::pyramid::MIPS as usize - 1,
            Self::IntegratedGpu => crate::pyramid::MIPS as usize - 2,
        }
    }

    /// Whether lightweight iGPU shader branches (`OPTICAL_FLAG_LOW_COST_IGPU`) should be enabled.
    #[inline]
    pub(crate) const fn is_low_cost_igpu(self) -> bool {
        matches!(self, Self::IntegratedGpu)
    }
}

/// Pure helper resolving [`OpticalQualityTier`] from an optional `NANODOCK_OPTICAL_TIER` override
/// and the adapter's [`wgpu::DeviceType`].
pub(crate) fn resolve_quality_tier(
    env_override: Option<&str>,
    device_type: wgpu::DeviceType,
) -> OpticalQualityTier {
    if let Some(raw) = env_override {
        match raw.trim().to_ascii_lowercase().as_str() {
            "full" => return OpticalQualityTier::Full,
            "igpu" | "low" | "integrated" => return OpticalQualityTier::IntegratedGpu,
            _ => {}
        }
    }
    match device_type {
        wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::Cpu | wgpu::DeviceType::VirtualGpu => {
            OpticalQualityTier::IntegratedGpu
        }
        wgpu::DeviceType::DiscreteGpu | wgpu::DeviceType::Other => OpticalQualityTier::Full,
    }
}

/// Detects the recommended [`OpticalQualityTier`] for `device`.
///
/// Respects the `NANODOCK_OPTICAL_TIER` environment variable when set (`"full"` -> [`OpticalQualityTier::Full`],
/// `"igpu"` / `"low"` / `"integrated"` -> [`OpticalQualityTier::IntegratedGpu`]); otherwise inspects
/// `device.adapter_info().device_type`.
pub fn detect_quality_tier(device: &wgpu::Device) -> OpticalQualityTier {
    let env_val = std::env::var("NANODOCK_OPTICAL_TIER").ok();
    resolve_quality_tier(env_val.as_deref(), device.adapter_info().device_type)
}
