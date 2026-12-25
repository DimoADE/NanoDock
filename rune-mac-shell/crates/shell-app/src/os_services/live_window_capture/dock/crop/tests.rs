use super::*;

#[test]
fn remote_cache_rejects_empty_frames_and_preserves_last_valid_size_on_resize() {
    use super::super::super::d3d11::create_bgra_d3d11_device;
    use super::super::super::readback::readback_cropped_bgra;

    let (device, context) = create_bgra_d3d11_device().unwrap();
    let mut slot = None;
    let source = ensure_bgra_texture(&device, &mut slot, [8, 8]).unwrap();
    let mut remote = WindowComposer::new(true);
    let mut direct = WindowComposer::with_mode(FrameGuardMode::Disabled);
    let mut local_first = WindowComposer::new(false);
    let upload = |composer: &mut WindowComposer, size: [u32; 2], pixels: &[[u8; 4]; 64]| {
        unsafe { context.UpdateSubresource(source, 0, None, pixels.as_ptr().cast(), 32, 0) };
        composer
            .cache_frame(&device, &context, source, size, |[w, h]| {
                Some([1, h - 2, w - 2, 2])
            })
            .unwrap()
    };
    let empty = [[0; 4]; 64];
    assert_eq!(upload(&mut direct, [8, 8], &empty), Some([8, 8]));
    assert_eq!(upload(&mut remote, [8, 8], &empty), None);
    assert!(remote.cached_texture().is_none());
    // Local first-frame guard must also reject all-zero initial frames before confirmation.
    assert_eq!(upload(&mut local_first, [8, 8], &empty), None);
    assert!(!local_first.confirmed_visible());
    assert!(local_first.cached_texture().is_none());

    let white = [[255; 4]; 64];
    assert_eq!(upload(&mut local_first, [8, 8], &white), Some([8, 8]));
    assert!(local_first.confirmed_visible());
    // After confirmation, subsequent updates take the zero-readback fast path.
    assert_eq!(upload(&mut local_first, [8, 8], &empty), Some([8, 8]));

    assert_eq!(upload(&mut remote, [8, 8], &white), Some([8, 8]));
    // Valid pixels above the glass and outside its right edge must not mask an empty overlap.
    let mut partial = empty;
    partial[3] = white[0];
    partial[3 * 8 + 5] = white[0];
    assert_eq!(upload(&mut remote, [6, 4], &partial), None);
    assert_eq!(remote.cached_size(), Some([8, 8]));
    let tex = remote.cached_texture().unwrap();
    assert_eq!(
        readback_cropped_bgra(&device, &context, tex, 0, 0, 1, 1).unwrap(),
        white[0]
    );

    // A single opaque black pixel at the edge of the overlap must suffice.
    let mut black = empty;
    black[3 * 8 + 4] = [0, 0, 0, 255];
    assert_eq!(upload(&mut remote, [6, 4], &black), Some([6, 4]));
    let tex = remote.cached_texture().unwrap();
    assert_eq!(
        readback_cropped_bgra(&device, &context, tex, 4, 3, 1, 1).unwrap(),
        black[28]
    );
}

fn dock_target() -> Target {
    Target {
        hwnd: 1,
        pos: (1131, 1880),
        size: (1577, 280),
        lens: [1180, 2037, 2659, 2149],
        allow_screenshots: true,
        wallpaper_only: false,
        active: true,
    }
}

#[test]
fn direct_copy_when_window_covers_full_dock_hwnd() {
    let target = dock_target();
    let visible = RECT {
        left: 376,
        top: 412,
        right: 3604,
        bottom: 2432,
    };
    let plan = plan_window_copy(target, visible, (370, 412), (3240, 2028)).unwrap();
    assert_eq!(
        plan,
        CopyPlan::Direct {
            crop: [761, 1468, 1577, 280]
        }
    );
}

#[test]
fn padded_copy_when_window_stops_at_dock_bottom_margin_or_above_headroom() {
    let target = dock_target();
    let visible = RECT {
        left: 831,
        top: 1960,
        right: 3288,
        bottom: 2150,
    };
    let plan = plan_window_copy(target, visible, (824, 1960), (2471, 197)).unwrap();
    assert_eq!(
        plan,
        CopyPlan::Padded {
            src: [307, 0, 1577, 190],
            dst: [0, 80],
            dst_size: [1577, 280],
        }
    );
    let lens = Target {
        pos: (target.pos.0, 2146),
        size: (target.size.0, 64),
        ..target
    };
    let plan = plan_window_copy(lens, visible, (824, 1960), (2471, 197)).unwrap();
    assert_eq!(plan.source_rect(), [307, 186, 1577, 4]);
}

#[test]
fn same_capture_session_ignores_lens_only_changes() {
    let a = dock_target();
    let mut b = a;
    b.lens = [1150, 2035, 2680, 2149];
    assert!(same_capture_session(a, b));
    b.pos.0 += 1;
    assert!(!same_capture_session(a, b));
}

#[test]
fn padded_copy_edge_clamps_all_four_borders_and_corners_on_gpu() {
    use windows::Win32::Graphics::Direct3D11::{
        D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_SUBRESOURCE_DATA,
        D3D11_USAGE_STAGING,
    };
    let Ok((device, context)) = super::super::super::d3d11::create_bgra_d3d11_device() else {
        return;
    };
    let (sw, sh) = (8u32, 6u32);
    let mut src_px = vec![0u8; (sw * sh * 4) as usize];
    for y in 0..sh {
        for x in 0..sw {
            let i = ((y * sw + x) * 4) as usize;
            src_px[i..i + 4].copy_from_slice(&[
                (x * 20 + 10) as u8,
                (y * 30 + 15) as u8,
                200,
                255,
            ]);
        }
    }
    let src_desc = D3D11_TEXTURE2D_DESC {
        Width: sw,
        Height: sh,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        ..Default::default()
    };
    let init = D3D11_SUBRESOURCE_DATA {
        pSysMem: src_px.as_ptr().cast(),
        SysMemPitch: sw * 4,
        SysMemSlicePitch: 0,
    };
    let mut src_tex = None;
    unsafe { device.CreateTexture2D(&src_desc, Some(&init), Some(&mut src_tex)) }.unwrap();
    let src_tex = src_tex.unwrap();

    let (dw, dh) = (20u32, 17u32);
    let mut slot = None;
    let dst_tex = ensure_bgra_texture(&device, &mut slot, [dw, dh])
        .unwrap()
        .clone();
    // Copy a 4x3 slice [2..6, 1..4] into dst at offset (5, 7); gaps are left=5, right=11, top=7, bottom=7.
    copy_and_clamp_edges(&context, &src_tex, &dst_tex, [2, 1, 4, 3], [5, 7], [dw, dh]);

    let rb_desc = D3D11_TEXTURE2D_DESC {
        Width: dw,
        Height: dh,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_STAGING,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        ..Default::default()
    };
    let mut rb_tex = None;
    unsafe { device.CreateTexture2D(&rb_desc, None, Some(&mut rb_tex)) }.unwrap();
    let rb_tex = rb_tex.unwrap();
    unsafe { context.CopyResource(&rb_tex, &dst_tex) };
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    unsafe { context.Map(&rb_tex, 0, D3D11_MAP_READ, 0, Some(&mut mapped)) }.unwrap();
    let pitch = mapped.RowPitch as usize;
    let ptr = mapped.pData.cast::<u8>();
    for y in 0..dh {
        let cy = (y.clamp(7, 9) - 7 + 1) as u8;
        for x in 0..dw {
            let cx = (x.clamp(5, 8) - 5 + 2) as u8;
            let got = unsafe {
                std::slice::from_raw_parts(ptr.add(y as usize * pitch + x as usize * 4), 4)
            };
            assert_eq!(
                got,
                &[cx * 20 + 10, cy * 30 + 15, 200, 255],
                "mismatch at ({x},{y})"
            );
        }
    }
    unsafe { context.Unmap(&rb_tex, 0) };
}

#[test]
fn wallpaper_only_change_forces_new_capture_session_and_shell_titles_excluded() {
    let a = dock_target();
    let b = Target { wallpaper_only: true, ..a };
    assert!(!same_capture_session(a, b));
    assert!(same_capture_session(b, b));
    assert!(super::super::source::is_nanodock_shell_overlay_title("NanoDock"));
    assert!(super::super::source::is_nanodock_shell_overlay_title("Rune Dock"));
    assert!(!super::super::source::is_nanodock_shell_overlay_title("Visual Studio Code"));
}
