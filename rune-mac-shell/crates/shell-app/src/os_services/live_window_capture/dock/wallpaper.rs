//! Captures a screen-aligned crop of the desktop wallpaper into a client-sized opaque BGRA8
//! `ID3D11Texture2D` for Dock Liquid Glass refraction WITHOUT ever calling `PrintWindow` on
//! `Progman` or any `WorkerW` hosting `SHELLDLL_DefView` (which sends `WM_PRINT` to
//! `SysListView32` and visibly refreshes/flickers Windows desktop icons on minimize/close).

use std::ffi::c_void;
use std::mem::size_of;
use std::path::PathBuf;
use std::time::SystemTime;

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_SHADER_RESOURCE, D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    ID3D11Device, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Gdi::{
    COLOR_DESKTOP, GetMonitorInfoW, GetSysColor, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MonitorFromRect,
};
use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Shell::{
    DESKTOP_WALLPAPER_POSITION, DWPOS_CENTER, DWPOS_FIT, DWPOS_SPAN, DWPOS_STRETCH, DWPOS_TILE,
    DesktopWallpaper, IDesktopWallpaper,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SPI_GETDESKWALLPAPER, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    SystemParametersInfoW,
};

use super::Target;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WallpaperFit {
    Center,
    Tile,
    Stretch,
    Fit,
    Fill,
    Span,
}

/// Lightweight fingerprint of everything that affects the rendered wallpaper crop. When it is
/// unchanged, [`capture_wallpaper_texture_if_changed`] skips decoding, CPU resampling, GPU upload,
/// and `wallpaper_gen` bumps completely.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct WallpaperFingerprint {
    path: Option<PathBuf>,
    file_len: u64,
    file_modified: Option<SystemTime>,
    fit: WallpaperFit,
    bg_bgr: [u8; 3],
    canvas: (i32, i32, i32, i32),
    target_pos: (i32, i32),
    target_size: (i32, i32),
}

fn wallpaper_fingerprint(spec: &MonitorWallpaperSpec, target: Target) -> WallpaperFingerprint {
    let (file_len, file_modified) = spec
        .path
        .as_deref()
        .and_then(|p| std::fs::metadata(p).ok())
        .map(|m| (m.len(), m.modified().ok()))
        .unwrap_or((0, None));
    WallpaperFingerprint {
        path: spec.path.clone(),
        file_len,
        file_modified,
        fit: spec.fit,
        bg_bgr: spec.bg_bgr,
        canvas: (
            spec.canvas_rect.left,
            spec.canvas_rect.top,
            spec.canvas_rect.right,
            spec.canvas_rect.bottom,
        ),
        target_pos: target.pos,
        target_size: target.size,
    }
}

#[derive(Clone, Debug)]
struct MonitorWallpaperSpec {
    canvas_rect: RECT,
    path: Option<PathBuf>,
    fit: WallpaperFit,
    bg_bgr: [u8; 3],
}

fn colorref_to_bgr(colorref: u32) -> [u8; 3] {
    let r = (colorref & 0xFF) as u8;
    let g = ((colorref >> 8) & 0xFF) as u8;
    let b = ((colorref >> 16) & 0xFF) as u8;
    [b, g, r]
}

fn map_dwpos(pos: DESKTOP_WALLPAPER_POSITION) -> WallpaperFit {
    if pos == DWPOS_CENTER {
        WallpaperFit::Center
    } else if pos == DWPOS_TILE {
        WallpaperFit::Tile
    } else if pos == DWPOS_STRETCH {
        WallpaperFit::Stretch
    } else if pos == DWPOS_FIT {
        WallpaperFit::Fit
    } else if pos == DWPOS_SPAN {
        WallpaperFit::Span
    } else {
        WallpaperFit::Fill
    }
}

fn target_monitor_rect(target: Target) -> RECT {
    let target_rc = RECT {
        left: target.pos.0,
        top: target.pos.1,
        right: target.pos.0.saturating_add(target.size.0.max(1)),
        bottom: target.pos.1.saturating_add(target.size.1.max(1)),
    };
    let hmon = unsafe { MonitorFromRect(&target_rc, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !hmon.is_invalid() && unsafe { GetMonitorInfoW(hmon, &mut info) }.as_bool() {
        info.rcMonitor
    } else {
        target_rc
    }
}

fn virtual_screen_rect() -> RECT {
    unsafe {
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let w = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1);
        let h = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1);
        RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        }
    }
}

fn rect_overlap_area(a: RECT, b: RECT) -> i64 {
    let w = (a.right.min(b.right) - a.left.max(b.left)).max(0) as i64;
    let h = (a.bottom.min(b.bottom) - a.top.max(b.top)).max(0) as i64;
    w * h
}

fn query_via_desktop_wallpaper_com(target: Target) -> Option<MonitorWallpaperSpec> {
    let wp: IDesktopWallpaper =
        unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_LOCAL_SERVER) }.ok()?;
    let fit = unsafe { wp.GetPosition() }
        .map(map_dwpos)
        .unwrap_or(WallpaperFit::Fill);
    let bg_bgr = unsafe { wp.GetBackgroundColor() }
        .map(|c| colorref_to_bgr(c.0))
        .unwrap_or_else(|_| colorref_to_bgr(unsafe { GetSysColor(COLOR_DESKTOP) }));

    let target_rc = RECT {
        left: target.pos.0,
        top: target.pos.1,
        right: target.pos.0.saturating_add(target.size.0.max(1)),
        bottom: target.pos.1.saturating_add(target.size.1.max(1)),
    };

    let count = unsafe { wp.GetMonitorDevicePathCount() }.ok()?;
    let mut best: Option<(i64, RECT, Option<PathBuf>)> = None;
    for idx in 0..count {
        let Ok(id_pwstr) = (unsafe { wp.GetMonitorDevicePathAt(idx) }) else {
            continue;
        };
        let mon_rc_res = unsafe { wp.GetMonitorRECT(id_pwstr) };
        let path_opt = unsafe { wp.GetWallpaper(id_pwstr) }.ok().and_then(|p| {
            let s = unsafe { p.to_string() }.unwrap_or_default();
            unsafe { CoTaskMemFree(Some(p.0.cast())) };
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
        });
        unsafe { CoTaskMemFree(Some(id_pwstr.0.cast())) };
        let Ok(mon_rc) = mon_rc_res else {
            continue;
        };
        let area = rect_overlap_area(target_rc, mon_rc);
        if best.as_ref().is_none_or(|(best_area, _, _)| area > *best_area) {
            best = Some((area, mon_rc, path_opt));
        }
    }

    let (_, mon_rc, path) = best?;
    let canvas_rect = if fit == WallpaperFit::Span {
        virtual_screen_rect()
    } else {
        mon_rc
    };
    Some(MonitorWallpaperSpec {
        canvas_rect,
        path,
        fit,
        bg_bgr,
    })
}

fn query_via_spi_fallback(target: Target) -> MonitorWallpaperSpec {
    let mut buf = [0u16; 520];
    let path = if unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            Some(buf.as_mut_ptr().cast::<c_void>()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .is_ok()
    {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..end]);
        let trimmed = s.trim();
        (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
    } else {
        None
    };
    let fit = windows_registry::CURRENT_USER
        .open(r"Control Panel\Desktop")
        .ok()
        .map(|k| {
            let tile = k.get_string("TileWallpaper").unwrap_or_default();
            let style = k.get_string("WallpaperStyle").unwrap_or_default();
            if tile.trim() == "1" {
                WallpaperFit::Tile
            } else {
                match style.trim() {
                    "0" => WallpaperFit::Center,
                    "2" => WallpaperFit::Stretch,
                    "6" => WallpaperFit::Fit,
                    "10" => WallpaperFit::Fill,
                    "22" => WallpaperFit::Span,
                    _ => WallpaperFit::Fill,
                }
            }
        })
        .unwrap_or(WallpaperFit::Fill);
    let canvas_rect = if fit == WallpaperFit::Span {
        virtual_screen_rect()
    } else {
        target_monitor_rect(target)
    };
    MonitorWallpaperSpec {
        canvas_rect,
        path,
        fit,
        bg_bgr: colorref_to_bgr(unsafe { GetSysColor(COLOR_DESKTOP) }),
    }
}

struct DecodedWallpaper {
    width: u32,
    height: u32,
    orig_width: u32,
    orig_height: u32,
    rgba: Vec<u8>,
}

/// Decodes `path` once via WIC; the returned RGBA buffer is owned by the caller and dropped right
/// after the GPU upload so multi-megabyte CPU pixel buffers are never pinned in a static cache.
fn decode_wallpaper(path: &std::path::Path) -> Option<DecodedWallpaper> {
    let (decoded, orig_w, orig_h) =
        shell_win32::decode_photo_file_rgba_with_source_size(path, 3840).ok()?;
    if decoded.width == 0 || decoded.height == 0 {
        return None;
    }
    Some(DecodedWallpaper {
        width: decoded.width,
        height: decoded.height,
        orig_width: orig_w.max(decoded.width),
        orig_height: orig_h.max(decoded.height),
        rgba: decoded.rgba,
    })
}

/// Computes `(src_origin, dst_origin, copy_size)` for intersecting `target` with `desktop_rc`.
#[allow(dead_code)]
pub(super) fn wallpaper_overlap(
    target: Target,
    desktop_rc: RECT,
) -> Option<([i32; 2], [i32; 2], [i32; 2])> {
    let (tw, th) = target.size;
    if tw <= 0 || th <= 0 || desktop_rc.right <= desktop_rc.left || desktop_rc.bottom <= desktop_rc.top {
        return None;
    }
    let tx0 = target.pos.0;
    let ty0 = target.pos.1;
    let tx1 = tx0.checked_add(tw)?;
    let ty1 = ty0.checked_add(th)?;
    let ix0 = tx0.max(desktop_rc.left);
    let iy0 = ty0.max(desktop_rc.top);
    let ix1 = tx1.min(desktop_rc.right);
    let iy1 = ty1.min(desktop_rc.bottom);
    if ix1 <= ix0 || iy1 <= iy0 {
        return None;
    }
    Some((
        [ix0 - desktop_rc.left, iy0 - desktop_rc.top],
        [ix0 - tx0, iy0 - ty0],
        [ix1 - ix0, iy1 - iy0],
    ))
}

fn sample_bilinear_rgba_to_bgra(
    rgba: &[u8],
    img_w: u32,
    img_h: u32,
    fx: f32,
    fy: f32,
) -> [u8; 4] {
    let max_x = (img_w - 1) as f32;
    let max_y = (img_h - 1) as f32;
    let cx = fx.clamp(0.0, max_x);
    let cy = fy.clamp(0.0, max_y);
    let x0 = cx.floor() as u32;
    let y0 = cy.floor() as u32;
    let x1 = (x0 + 1).min(img_w - 1);
    let y1 = (y0 + 1).min(img_h - 1);
    let tx = cx - x0 as f32;
    let ty = cy - y0 as f32;

    let idx = |x: u32, y: u32| ((y as usize) * (img_w as usize) + (x as usize)) * 4;
    let i00 = idx(x0, y0);
    let i10 = idx(x1, y0);
    let i01 = idx(x0, y1);
    let i11 = idx(x1, y1);
    let w00 = (1.0 - tx) * (1.0 - ty);
    let w10 = tx * (1.0 - ty);
    let w01 = (1.0 - tx) * ty;
    let w11 = tx * ty;

    let blend = |ch: usize| -> u8 {
        let v = rgba[i00 + ch] as f32 * w00
            + rgba[i10 + ch] as f32 * w10
            + rgba[i01 + ch] as f32 * w01
            + rgba[i11 + ch] as f32 * w11;
        v.round().clamp(0.0, 255.0) as u8
    };
    [blend(2), blend(1), blend(0), 255]
}

#[derive(Clone, Copy)]
struct WallpaperImageRef<'a> {
    width: u32,
    height: u32,
    orig_width: u32,
    orig_height: u32,
    rgba: &'a [u8],
}

fn render_wallpaper_crop_bgra(
    target: Target,
    canvas_rect: RECT,
    img: Option<WallpaperImageRef<'_>>,
    fit: WallpaperFit,
    bg_bgr: [u8; 3],
) -> Option<Vec<u8>> {
    let dst_w = usize::try_from(target.size.0).ok()?;
    let dst_h = usize::try_from(target.size.1).ok()?;
    if dst_w == 0 || dst_h == 0 {
        return None;
    }
    let len = dst_w.checked_mul(dst_h)?.checked_mul(4)?;
    let bg_px = [bg_bgr[0], bg_bgr[1], bg_bgr[2], 255u8];
    let mut out = vec![0u8; len];
    let (pixels, _) = out.as_chunks_mut::<4>();
    for px in pixels {
        *px = bg_px;
    }
    let Some(img) = img else {
        return Some(out);
    };
    let (img_w, img_h, rgba) = (img.width, img.height, img.rgba);
    if img_w == 0 || img_h == 0 || rgba.len() < (img_w as usize) * (img_h as usize) * 4 {
        return Some(out);
    }

    let cw = (canvas_rect.right - canvas_rect.left).max(1) as f32;
    let ch = (canvas_rect.bottom - canvas_rect.top).max(1) as f32;
    let iw = img_w as f32;
    let ih = img_h as f32;
    let orig_w = img.orig_width.max(1);
    let orig_h = img.orig_height.max(1);
    let ow = orig_w as f32;
    let oh = orig_h as f32;

    // Precompute placement rectangle in canvas coordinates using true EXIF-oriented source
    // dimensions so `Center` and `Tile` never shrink >3840px wallpapers and pull off-screen
    // bottom artwork into the Dock reflection band.
    let (draw_x, draw_y, draw_w, draw_h) = match fit {
        WallpaperFit::Fill | WallpaperFit::Span => {
            let scale = (cw / ow).max(ch / oh);
            let dw = ow * scale;
            let dh = oh * scale;
            ((cw - dw) * 0.5, (ch - dh) * 0.5, dw, dh)
        }
        WallpaperFit::Fit => {
            let scale = (cw / ow).min(ch / oh);
            let dw = ow * scale;
            let dh = oh * scale;
            ((cw - dw) * 0.5, (ch - dh) * 0.5, dw, dh)
        }
        WallpaperFit::Stretch => (0.0, 0.0, cw, ch),
        WallpaperFit::Center => ((cw - ow) * 0.5, (ch - oh) * 0.5, ow, oh),
        WallpaperFit::Tile => (0.0, 0.0, ow, oh),
    };

    let origin_dx = (target.pos.0 - canvas_rect.left) as f32;
    let origin_dy = (target.pos.1 - canvas_rect.top) as f32;
    let max_vis_x = (cw - 0.5).max(0.5);
    let max_vis_y = (ch - 0.5).max(0.5);

    for y in 0..dst_h {
        // Clamp strictly within the visible monitor canvas [0, ch) so Dock shadow margins
        // extending past the screen edge never reveal off-screen hidden bottom wallpaper rows.
        let cy = (origin_dy + y as f32 + 0.5).clamp(0.5, max_vis_y);
        let row = &mut out[y * dst_w * 4..(y + 1) * dst_w * 4];
        for x in 0..dst_w {
            let cx = (origin_dx + x as f32 + 0.5).clamp(0.5, max_vis_x);
            let sample = if fit == WallpaperFit::Tile {
                let tx = (cx.floor() as i32).rem_euclid(orig_w as i32) as f32;
                let ty = (cy.floor() as i32).rem_euclid(orig_h as i32) as f32;
                let fx = ((tx + 0.5) / ow) * iw - 0.5;
                let fy = ((ty + 0.5) / oh) * ih - 0.5;
                sample_bilinear_rgba_to_bgra(rgba, img_w, img_h, fx, fy)
            } else if cx < draw_x || cx >= draw_x + draw_w || cy < draw_y || cy >= draw_y + draw_h {
                bg_px
            } else {
                let fx = ((cx - draw_x) / draw_w) * iw - 0.5;
                let fy = ((cy - draw_y) / draw_h) * ih - 0.5;
                sample_bilinear_rgba_to_bgra(rgba, img_w, img_h, fx, fy)
            };
            row[x * 4..x * 4 + 4].copy_from_slice(&sample);
        }
    }
    Some(out)
}

fn transcoded_wallpaper_path() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    let p = PathBuf::from(appdata)
        .join("Microsoft")
        .join("Windows")
        .join("Themes")
        .join("TranscodedWallpaper");
    p.is_file().then_some(p)
}

/// Captures the wallpaper region beneath `target` into a default-usage BGRA8 GPU texture purely
/// from `IDesktopWallpaper` / `SPI_GETDESKWALLPAPER` + WIC decode (never invoking `PrintWindow` on
/// `Progman` / `SHELLDLL_DefView`, eliminating desktop icon flicker on minimize/close).
///
/// Returns `Ok(None)` when the wallpaper fingerprint is unchanged from `last_fingerprint`, skipping
/// WIC decode, the scalar CPU resample loop, the GPU upload, and the caller's `wallpaper_gen` bump.
pub(super) fn capture_wallpaper_texture_if_changed(
    device: &ID3D11Device,
    target: Target,
    _desktop_hwnd: HWND,
    last_fingerprint: &mut Option<WallpaperFingerprint>,
) -> Result<Option<ID3D11Texture2D>, String> {
    let mut spec = query_via_desktop_wallpaper_com(target)
        .unwrap_or_else(|| query_via_spi_fallback(target));
    let had_image_path = spec.path.is_some();
    if spec.path.as_ref().is_none_or(|p| !p.is_file())
        && let Some(fallback) = transcoded_wallpaper_path()
    {
        spec.path = Some(fallback);
    }
    let fingerprint = wallpaper_fingerprint(&spec, target);
    if last_fingerprint.as_ref() == Some(&fingerprint) {
        return Ok(None);
    }
    // Decode into a local buffer (no static cache); dropped right after the GPU upload below.
    let decoded = spec.path.as_deref().and_then(decode_wallpaper).or_else(|| {
        transcoded_wallpaper_path()
            .filter(|fb| spec.path.as_ref() != Some(fb))
            .and_then(|fb| decode_wallpaper(&fb))
    });
    if decoded.is_none() && (had_image_path || spec.path.is_some()) {
        // Avoid silently uploading an opaque COLOR_DESKTOP black slab that would suppress
        // HostBackdrop fallback when Windows Spotlight or a custom wallpaper cannot be decoded.
        return Err("desktop wallpaper image decode failed".to_string());
    }
    let img_ref = decoded.as_ref().map(|d| WallpaperImageRef {
        width: d.width,
        height: d.height,
        orig_width: d.orig_width,
        orig_height: d.orig_height,
        rgba: d.rgba.as_slice(),
    });
    let bgra = render_wallpaper_crop_bgra(target, spec.canvas_rect, img_ref, spec.fit, spec.bg_bgr)
        .ok_or_else(|| "desktop wallpaper crop unavailable".to_string())?;
    drop(decoded);
    let (w, h) = (target.size.0 as u32, target.size.1 as u32);
    let desc = D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let init = D3D11_SUBRESOURCE_DATA {
        pSysMem: bgra.as_ptr().cast(),
        SysMemPitch: w * 4,
        SysMemSlicePitch: 0,
    };
    let mut tex = None;
    unsafe { device.CreateTexture2D(&desc, Some(&init), Some(&mut tex)) }
        .map_err(|e| format!("create D3D11 wallpaper texture: {e}"))?;
    drop(bgra);
    let tex = tex.ok_or_else(|| "create D3D11 wallpaper texture: null".to_string())?;
    *last_fingerprint = Some(fingerprint);
    Ok(Some(tex))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wallpaper_overlap_handles_negative_multimonitor_and_edge_clamping() {
        let desktop = RECT {
            left: -1920,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let target = Target {
            hwnd: 1,
            pos: (-1500, 960),
            size: (600, 140),
            lens: [-1480, 980, -920, 1080],
            allow_screenshots: true,
            wallpaper_only: false,
            active: true,
        };
        assert_eq!(
            wallpaper_overlap(target, desktop),
            Some(([420, 960], [0, 0], [600, 120]))
        );
    }

    #[test]
    fn render_wallpaper_crop_supports_fill_and_solid_fallback_without_progman() {
        let canvas = RECT {
            left: 0,
            top: 0,
            right: 4,
            bottom: 4,
        };
        let target = Target {
            hwnd: 1,
            pos: (0, 2),
            size: (4, 2),
            lens: [0, 2, 4, 4],
            allow_screenshots: true,
            wallpaper_only: false,
            active: true,
        };
        // Top half red (RGBA), bottom half blue (RGBA).
        let mut img = Vec::with_capacity(4 * 4 * 4);
        for y in 0..4 {
            for _ in 0..4 {
                if y < 2 {
                    img.extend_from_slice(&[255, 0, 0, 255]);
                } else {
                    img.extend_from_slice(&[0, 0, 255, 255]);
                }
            }
        }
        let crop = render_wallpaper_crop_bgra(
            target,
            canvas,
            Some(WallpaperImageRef {
                width: 4,
                height: 4,
                orig_width: 4,
                orig_height: 4,
                rgba: &img,
            }),
            WallpaperFit::Fill,
            [10, 20, 30],
        )
        .unwrap();
        // Bottom half in BGRA must be pure blue ([255, 0, 0, 255]).
        assert_eq!(&crop[0..4], &[255, 0, 0, 255]);

        let solid = render_wallpaper_crop_bgra(
            target,
            canvas,
            None,
            WallpaperFit::Fill,
            [11, 22, 33],
        )
        .unwrap();
        assert_eq!(&solid[0..4], &[11, 22, 33, 255]);
    }

    #[test]
    fn oversized_wallpaper_never_reflects_hidden_offscreen_bottom_in_center_or_fill() {
        // 4x8 logical wallpaper downscaled 2x to 2x4 decoded buffer:
        // top 2 rows (y 0..2): red, middle 4 rows (y 2..6): green (visible on 4x4 monitor),
        // bottom 2 rows (y 6..8): blue (hidden below monitor edge!).
        let mut decoded = Vec::with_capacity(2 * 4 * 4);
        for y in 0..4 {
            let px = match y {
                0 => [255, 0, 0, 255],
                1 | 2 => [0, 255, 0, 255],
                _ => [0, 0, 255, 255],
            };
            for _ in 0..2 {
                decoded.extend_from_slice(&px);
            }
        }
        let canvas = RECT { left: 0, top: 0, right: 4, bottom: 4 };
        // Target sits at bottom edge AND extends 2px past monitor bottom (shadow margin).
        let target = Target {
            hwnd: 1,
            pos: (0, 3),
            size: (4, 3),
            lens: [0, 3, 4, 4],
            allow_screenshots: true,
            wallpaper_only: false,
            active: true,
        };
        let img = WallpaperImageRef {
            width: 2,
            height: 4,
            orig_width: 4,
            orig_height: 8,
            rgba: &decoded,
        };
        for fit in [WallpaperFit::Center, WallpaperFit::Fill] {
            let crop = render_wallpaper_crop_bgra(target, canvas, Some(img), fit, [0, 0, 0])
                .expect("crop");
            // Row 0 is the bottom-most visible monitor row (y=3.5 -> fy=2.25, predominantly green,
            // never pure hidden blue [255, 0, 0]); shadow rows extending past canvas.bottom must
            // clamp identically to Row 0 rather than drifting into the off-screen blue band.
            let visible_bottom_px = &crop[0..4];
            assert!(
                visible_bottom_px[1] >= 180 && visible_bottom_px[0] <= 70,
                "fit={fit:?} visible bottom row leaked hidden offscreen artwork: {visible_bottom_px:?}"
            );
            for row in 1..3 {
                let px = &crop[row * 4 * 4..row * 4 * 4 + 4];
                assert_eq!(
                    px, visible_bottom_px,
                    "fit={fit:?} offscreen shadow row={row} must clamp to visible bottom edge"
                );
            }
        }
    }
}
