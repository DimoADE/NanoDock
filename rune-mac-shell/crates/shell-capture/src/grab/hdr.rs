use std::sync::{Arc, Mutex, OnceLock};

use crate::model::RgbaBuffer;

static DEFAULT_HDR_LUT: OnceLock<Box<[u8; 65536]>> = OnceLock::new();
static DYNAMIC_HDR_LUT: Mutex<Option<(u32, Arc<[u8; 65536]>)>> = Mutex::new(None);

fn compute_exposure(sdr_white_nits: f32) -> f32 {
    if sdr_white_nits.is_finite() && sdr_white_nits > 1.0 {
        80.0 / sdr_white_nits
    } else {
        1.0
    }
}

fn build_f16_tonemap_lut(exposure: f32) -> Box<[u8; 65536]> {
    let mut lut = vec![0u8; 65536].into_boxed_slice();
    // Positive finite binary16 values occupy `0x0000..0x7C00`; `0x7C00..=0x7FFF` are +Inf/NaN
    // and `0x8000..=0xFFFF` are negative/-Inf/NaN, all of which map to `0`.
    for bits in 0u16..0x7C00 {
        let lin = f16_to_f32(bits) * exposure;
        lut[usize::from(bits)] = linear_to_srgb_u8(aces_tonemap_channel(lin));
    }
    lut.try_into().expect("f16 LUT length must be 65536")
}

fn with_tonemap_lut<R>(sdr_white_nits: f32, f: impl FnOnce(&[u8; 65536]) -> R) -> R {
    let exposure = compute_exposure(sdr_white_nits);
    if exposure == 1.0 {
        let lut = DEFAULT_HDR_LUT.get_or_init(|| build_f16_tonemap_lut(1.0));
        return f(lut);
    }

    let key = sdr_white_nits.to_bits();
    if let Ok(guard) = DYNAMIC_HDR_LUT.lock()
        && let Some((cached_key, cached_lut)) = guard.as_ref()
        && *cached_key == key
    {
        let lut = Arc::clone(cached_lut);
        drop(guard);
        return f(&lut);
    }

    let built: Arc<[u8; 65536]> = Arc::from(build_f16_tonemap_lut(exposure));
    if let Ok(mut guard) = DYNAMIC_HDR_LUT.lock() {
        *guard = Some((key, Arc::clone(&built)));
    }
    f(&built)
}

/// Decodes an IEEE-754 binary16 half-precision float into an `f32`.
#[must_use]
pub fn f16_to_f32(bits: u16) -> f32 {
    let sign = u32::from(bits & 0x8000) << 16;
    let exp = u32::from((bits >> 10) & 0x1F);
    let mant = u32::from(bits & 0x03FF);

    let f32_bits = if exp == 0 {
        if mant == 0 {
            sign
        } else {
            // Subnormal half-precision value: normalize into f32 exponent range.
            let mut m = mant;
            let mut e: i32 = -14;
            while (m & 0x0400) == 0 {
                m <<= 1;
                e -= 1;
            }
            m &= 0x03FF;
            let f_exp = ((e + 127) as u32) << 23;
            sign | f_exp | (m << 13)
        }
    } else if exp == 31 {
        // Infinity or NaN.
        sign | 0x7F80_0000 | (mant << 13)
    } else {
        let f_exp = (exp + (127 - 15)) << 23;
        sign | f_exp | (mant << 13)
    };

    f32::from_bits(f32_bits)
}

/// Applies the ACES Filmic tone-mapping curve (Narkowicz approximation) to a linear HDR channel.
///
/// Negative / NaN inputs are clamped to `0.0`; unbounded HDR highlights smoothly compress toward
/// `1.0` without hard clipping or channel blowout.
#[must_use]
pub fn aces_tonemap_channel(linear: f32) -> f32 {
    if !linear.is_finite() || linear <= 0.0 {
        return 0.0;
    }
    const A: f32 = 2.51;
    const B: f32 = 0.03;
    const C: f32 = 2.43;
    const D: f32 = 0.59;
    const E: f32 = 0.14;

    // Apply Narkowicz's recommended 0.6 pre-exposure so linear 0.18 maps to classic ~18% mid-gray
    // and SDR white (1.0) retains filmic headroom while HDR highlights roll off smoothly.
    let x = linear * 0.6;
    let num = x * (A * x + B);
    let den = x * (C * x + D) + E;
    (num / den).clamp(0.0, 1.0)
}

/// Converts a linear `[0.0, 1.0]` channel value to an 8-bit sRGB encoded byte (IEC 61966-2-1).
#[must_use]
pub fn linear_to_srgb_u8(linear: f32) -> u8 {
    let x = if linear.is_finite() {
        linear.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let srgb = if x <= 0.003_130_8 {
        12.92 * x
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    };
    (srgb.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Tone-maps a Windows scRGB `DXGI_FORMAT_R16G16B16A16_FLOAT` frame into an SDR sRGB `RgbaBuffer`.
///
/// In Windows scRGB, `1.0` corresponds to 80 nits; `sdr_white_nits` (typically `80.0` or display
/// SDR white level) scales exposure before ACES filmic compression.
#[must_use]
pub fn tonemap_rgba16f_to_rgba8(
    src: &[u8],
    width: u32,
    height: u32,
    row_pitch: usize,
    sdr_white_nits: f32,
) -> RgbaBuffer {
    let w = width as usize;
    let h = height as usize;
    let mut pixels = vec![0u8; w.saturating_mul(h).saturating_mul(4)];
    if w == 0 || h == 0 {
        return RgbaBuffer {
            width,
            height,
            pixels,
        };
    }

    let dst_row_bytes = w.saturating_mul(4);

    with_tonemap_lut(sdr_white_nits, |lut| {
        for y in 0..h {
            let row_start = y.saturating_mul(row_pitch);
            let dst_start = y.saturating_mul(dst_row_bytes);
            if row_start >= src.len() {
                break;
            }
            let avail_px = ((src.len() - row_start) / 8).min(w);
            let s_row = &src[row_start..row_start + avail_px * 8];
            let d_row = &mut pixels[dst_start..dst_start + avail_px * 4];

            for (sp, dp) in s_row
                .as_chunks::<8>()
                .0
                .iter()
                .zip(d_row.as_chunks_mut::<4>().0.iter_mut())
            {
                dp[0] = lut[usize::from(u16::from_le_bytes([sp[0], sp[1]]))];
                dp[1] = lut[usize::from(u16::from_le_bytes([sp[2], sp[3]]))];
                dp[2] = lut[usize::from(u16::from_le_bytes([sp[4], sp[5]]))];
                dp[3] = 255;
            }
        }
    });

    RgbaBuffer {
        width,
        height,
        pixels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hdr_64kb_lut_matches_scalar_pipeline_for_all_65536_f16_bit_patterns() {
        for &sdr_white_nits in &[80.0f32, 200.0, 240.0, 400.0, 0.0, f32::NAN] {
            let exposure = compute_exposure(sdr_white_nits);
            with_tonemap_lut(sdr_white_nits, |lut| {
                for bits in 0u16..=u16::MAX {
                    let expected = linear_to_srgb_u8(aces_tonemap_channel(
                        f16_to_f32(bits) * exposure,
                    ));
                    assert_eq!(
                        lut[usize::from(bits)],
                        expected,
                        "mismatch for sdr_white_nits={sdr_white_nits} bits=0x{bits:04X}"
                    );
                }
            });
        }
    }

    #[test]
    fn tonemap_rgba16f_handles_row_pitch_padding_and_dynamic_sdr_white() {
        // 2x2 image with 24-byte row pitch (8 bytes padding per row).
        let vals = [0x0000u16, 0x3C00, 0x4200, 0x7E00];
        let mut raw = vec![0u8; 2 * 24];
        for (idx, &v) in vals.iter().enumerate() {
            let row = idx / 2;
            let col = idx % 2;
            let off = row * 24 + col * 8;
            let b = v.to_le_bytes();
            raw[off..off + 2].copy_from_slice(&b);
            raw[off + 2..off + 4].copy_from_slice(&b);
            raw[off + 4..off + 6].copy_from_slice(&b);
            raw[off + 6..off + 8].copy_from_slice(&0x3C00u16.to_le_bytes());
        }

        let sdr_80 = tonemap_rgba16f_to_rgba8(&raw, 2, 2, 24, 80.0);
        let sdr_240 = tonemap_rgba16f_to_rgba8(&raw, 2, 2, 24, 240.0);
        assert_eq!(sdr_80.pixel_at(0, 0), Some([0, 0, 0, 255]));
        assert_eq!(sdr_80.pixel_at(1, 1), Some([0, 0, 0, 255])); // NaN -> 0
        assert!(sdr_80.pixel_at(1, 0).unwrap()[0] > sdr_240.pixel_at(1, 0).unwrap()[0]);
    }
}
