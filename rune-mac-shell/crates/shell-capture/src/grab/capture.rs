use super::dxgi::{capture_monitor_dxgi, is_likely_black_frame};
use super::gdi::{MonitorDescriptor, capture_monitor_gdi, enumerate_monitors};
use crate::model::{CapturedMonitor, VirtualCanvas};

fn capture_single_descriptor(desc: &MonitorDescriptor) -> Result<CapturedMonitor, String> {
    // Dual safeguard (from RustPin): skip uninitialized DXGI frames inside `capture_monitor_dxgi`
    // AND verify 64 sampled pixels are not all black before accepting DXGI; otherwise fall back
    // seamlessly to GDI `BitBlt(SRCCOPY | CAPTUREBLT)`.
    let image = match capture_monitor_dxgi(desc) {
        Ok(buf) if !is_likely_black_frame(&buf) => buf,
        _ => capture_monitor_gdi(desc)?,
    };
    Ok(CapturedMonitor {
        hmonitor: desc.hmonitor,
        origin_x: desc.origin_x,
        origin_y: desc.origin_y,
        width: desc.width,
        height: desc.height,
        dpi: desc.dpi,
        scale: desc.scale,
        is_primary: desc.is_primary,
        image,
    })
}

/// Captures all attached physical displays into a unified [`VirtualCanvas`].
///
/// Prefers transient DXGI Desktop Duplication (true HDR ACES tonemapping, SDR 8-bit passthrough)
/// and gracefully falls back to GDI `BitBlt(SRCCOPY | CAPTUREBLT)` per monitor when DXGI is
/// unavailable or returns an uninitialized black frame.
pub fn capture_all_monitors() -> Result<VirtualCanvas, String> {
    let descriptors = enumerate_monitors();
    if descriptors.is_empty() {
        return Err("no display monitors enumerated".to_string());
    }

    if descriptors.len() == 1 {
        let mon = capture_single_descriptor(&descriptors[0])?;
        return Ok(VirtualCanvas::from_monitors(vec![mon]));
    }

    // Parallelize multi-monitor capture across scoped threads while preserving monitor order.
    let results: Vec<Result<CapturedMonitor, String>> = std::thread::scope(|scope| {
        let handles: Vec<_> = descriptors
            .iter()
            .map(|desc| scope.spawn(move || capture_single_descriptor(desc)))
            .collect();
        handles
            .into_iter()
            .map(|h| {
                h.join()
                    .unwrap_or_else(|_| Err("monitor capture thread panicked".to_string()))
            })
            .collect()
    });

    let mut captured = Vec::with_capacity(results.len());
    for res in results {
        captured.push(res?);
    }
    Ok(VirtualCanvas::from_monitors(captured))
}

/// Captures only the display containing virtual physical coordinate `(x, y)`.
///
/// Falls back to the primary monitor if `(x, y)` lies outside every monitor rectangle.
pub fn capture_monitor_at_point(x: i32, y: i32) -> Result<VirtualCanvas, String> {
    let descriptors = enumerate_monitors();
    if descriptors.is_empty() {
        return Err("no display monitors enumerated".to_string());
    }

    let chosen = descriptors
        .iter()
        .find(|m| {
            x >= m.origin_x
                && x < m.origin_x.saturating_add(m.width as i32)
                && y >= m.origin_y
                && y < m.origin_y.saturating_add(m.height as i32)
        })
        .or_else(|| descriptors.iter().find(|m| m.is_primary))
        .unwrap_or(&descriptors[0]);

    let captured = capture_single_descriptor(chosen)?;
    Ok(VirtualCanvas::from_monitors(vec![captured]))
}
