use serde::{Deserialize, Serialize};

/// Pixel buffer in tightly packed straight-alpha RGBA8 layout (`width * height * 4` bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaBuffer {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// 2D magnified pixel grid sample centered on a cursor coordinate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MagnifierSample {
    pub grid_size: u32,
    pub pixels: Vec<[u8; 4]>,
    pub center_rgba: [u8; 4],
    pub hex: String,
    pub rgb_text: String,
    pub center_x: i32,
    pub center_y: i32,
}

/// Eyedropper color & 16x16 neighborhood sample in virtual desktop physical coordinates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EyedropperSample {
    pub vx: i32,
    pub vy: i32,
    pub rgba: [u8; 4],
    pub hex: String,
    pub rgb_text: String,
    pub grid: MagnifierSample,
}

/// Edge or corner handle used to resize a [`SelectionRect`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResizeEdge {
    North,
    South,
    East,
    West,
    NorthEast,
    NorthWest,
    SouthEast,
    SouthWest,
}

/// Axis-aligned selection rectangle in physical pixel coordinates (may be negative on multi-monitor).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SelectionRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// Snapshot of a single physical display with its desktop origin and DPI metadata.
#[derive(Debug, Clone, PartialEq)]
pub struct CapturedMonitor {
    pub hmonitor: isize,
    pub origin_x: i32,
    pub origin_y: i32,
    pub width: u32,
    pub height: u32,
    pub dpi: u32,
    pub scale: f32,
    pub is_primary: bool,
    pub image: RgbaBuffer,
}

/// Composite virtual canvas spanning one or more displays with potentially negative coordinates
/// and heterogeneous DPI scaling.
#[derive(Debug, Clone, PartialEq)]
pub struct VirtualCanvas {
    pub monitors: Vec<CapturedMonitor>,
    pub virtual_left: i32,
    pub virtual_top: i32,
    pub virtual_right: i32,
    pub virtual_bottom: i32,
}

pub(crate) fn format_hex_rgb(rgba: [u8; 4]) -> (String, String) {
    let hex = format!("#{:02X}{:02X}{:02X}", rgba[0], rgba[1], rgba[2]);
    let rgb = format!("RGB({}, {}, {})", rgba[0], rgba[1], rgba[2]);
    (hex, rgb)
}

impl RgbaBuffer {
    /// Creates an RGBA buffer filled with a uniform color.
    #[must_use]
    pub fn new_filled(width: u32, height: u32, rgba: [u8; 4]) -> Self {
        let count = (width as usize).saturating_mul(height as usize);
        let mut pixels = Vec::with_capacity(count.saturating_mul(4));
        for _ in 0..count {
            pixels.extend_from_slice(&rgba);
        }
        Self {
            width,
            height,
            pixels,
        }
    }

    /// Creates an RGBA buffer from raw bytes after validating exact byte length.
    #[must_use]
    pub fn from_raw(width: u32, height: u32, pixels: Vec<u8>) -> Option<Self> {
        let expected = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
        if pixels.len() != expected {
            return None;
        }
        Some(Self {
            width,
            height,
            pixels,
        })
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0 || self.pixels.is_empty()
    }

    /// Reads the RGBA pixel at `(x, y)` if in bounds.
    #[must_use]
    pub fn pixel_at(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        if idx + 4 > self.pixels.len() {
            return None;
        }
        Some([
            self.pixels[idx],
            self.pixels[idx + 1],
            self.pixels[idx + 2],
            self.pixels[idx + 3],
        ])
    }

    /// Writes the RGBA pixel at `(x, y)` if in bounds.
    pub fn set_pixel(&mut self, x: u32, y: u32, rgba: [u8; 4]) {
        if x >= self.width || y >= self.height {
            return;
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        if idx + 4 <= self.pixels.len() {
            self.pixels[idx..idx + 4].copy_from_slice(&rgba);
        }
    }

    /// Crops a sub-rectangle clamped to the buffer bounds. Returns `None` if empty.
    #[must_use]
    pub fn crop(&self, x: u32, y: u32, w: u32, h: u32) -> Option<RgbaBuffer> {
        if w == 0 || h == 0 || x >= self.width || y >= self.height {
            return None;
        }
        let cw = w.min(self.width - x);
        let ch = h.min(self.height - y);
        if cw == 0 || ch == 0 {
            return None;
        }
        let mut out = vec![0u8; (cw as usize) * (ch as usize) * 4];
        let src_stride = (self.width as usize) * 4;
        let dst_stride = (cw as usize) * 4;
        for row in 0..ch as usize {
            let src_start = (y as usize + row) * src_stride + (x as usize) * 4;
            let dst_start = row * dst_stride;
            out[dst_start..dst_start + dst_stride]
                .copy_from_slice(&self.pixels[src_start..src_start + dst_stride]);
        }
        Some(RgbaBuffer {
            width: cw,
            height: ch,
            pixels: out,
        })
    }

    /// Samples a square magnified pixel grid around `(cx, cy)`.
    ///
    /// Passing `radius = 8` yields a 16x16 grid covering `[cx - 8 .. cx + 8)` x `[cy - 8 .. cy + 8)`.
    #[must_use]
    pub fn sample_grid(&self, cx: i32, cy: i32, radius: u32) -> MagnifierSample {
        let r = radius as i32;
        let grid_size = (radius.saturating_mul(2)).max(1);
        let start_x = if radius == 0 { cx } else { cx - r };
        let start_y = if radius == 0 { cy } else { cy - r };

        let mut pixels = Vec::with_capacity((grid_size as usize) * (grid_size as usize));
        for dy in 0..grid_size as i32 {
            for dx in 0..grid_size as i32 {
                let px = start_x + dx;
                let py = start_y + dy;
                let rgba = if px >= 0 && py >= 0 {
                    self.pixel_at(px as u32, py as u32).unwrap_or([0, 0, 0, 0])
                } else {
                    [0, 0, 0, 0]
                };
                pixels.push(rgba);
            }
        }
        let center_rgba = if cx >= 0 && cy >= 0 {
            self.pixel_at(cx as u32, cy as u32).unwrap_or([0, 0, 0, 0])
        } else {
            [0, 0, 0, 0]
        };
        let (hex, rgb_text) = format_hex_rgb(center_rgba);
        MagnifierSample {
            grid_size,
            pixels,
            center_rgba,
            hex,
            rgb_text,
            center_x: cx,
            center_y: cy,
        }
    }
}

impl SelectionRect {
    #[must_use]
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self { left, top, right, bottom }
    }

    #[must_use]
    pub const fn from_xywh(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self { left: x, top: y, right: x.saturating_add(width), bottom: y.saturating_add(height) }
    }

    #[must_use]
    pub fn normalized(self) -> Self {
        Self {
            left: self.left.min(self.right),
            top: self.top.min(self.bottom),
            right: self.left.max(self.right),
            bottom: self.top.max(self.bottom),
        }
    }

    #[must_use]
    pub fn width(self) -> u32 {
        let n = self.normalized();
        n.right.saturating_sub(n.left).max(0) as u32
    }

    #[must_use]
    pub fn height(self) -> u32 {
        let n = self.normalized();
        n.bottom.saturating_sub(n.top).max(0) as u32
    }

    #[must_use]
    pub fn is_empty(self) -> bool {
        self.width() == 0 || self.height() == 0
    }

    #[must_use]
    pub fn contains_point(self, x: i32, y: i32) -> bool {
        let n = self.normalized();
        x >= n.left && x < n.right && y >= n.top && y < n.bottom
    }

    #[must_use]
    pub fn clamp_to_bounds(self, bounds: SelectionRect) -> Self {
        let n = self.normalized();
        let b = bounds.normalized();
        let left = n.left.clamp(b.left, b.right);
        let right = n.right.clamp(b.left, b.right);
        let top = n.top.clamp(b.top, b.bottom);
        let bottom = n.bottom.clamp(b.top, b.bottom);
        Self {
            left: left.min(right),
            top: top.min(bottom),
            right: left.max(right),
            bottom: top.max(bottom),
        }
    }

    /// Translates the selection rectangle by `(dx, dy)` while preserving its size inside `bounds`.
    #[must_use]
    pub fn nudge(self, dx: i32, dy: i32, bounds: SelectionRect) -> Self {
        let n = self.normalized();
        let b = bounds.normalized();
        let w = (n.right - n.left).min(b.right - b.left).max(0);
        let h = (n.bottom - n.top).min(b.bottom - b.top).max(0);
        let max_left = b.right - w;
        let max_top = b.bottom - h;
        let left = n.left.saturating_add(dx).clamp(b.left, max_left);
        let top = n.top.saturating_add(dy).clamp(b.top, max_top);
        Self { left, top, right: left + w, bottom: top + h }
    }

    /// Resizes one edge or corner of the selection rectangle while respecting `min_size` and `bounds`.
    #[must_use]
    pub fn resize_edge(
        self,
        edge: ResizeEdge,
        dx: i32,
        dy: i32,
        min_size: i32,
        bounds: SelectionRect,
    ) -> Self {
        let n = self.normalized();
        let b = bounds.normalized();
        let min_s = min_size.max(1);
        let mut left = n.left;
        let mut top = n.top;
        let mut right = n.right;
        let mut bottom = n.bottom;

        match edge {
            ResizeEdge::West | ResizeEdge::NorthWest | ResizeEdge::SouthWest => {
                let max_left = right.saturating_sub(min_s).max(b.left);
                left = left.saturating_add(dx).clamp(b.left, max_left);
            }
            ResizeEdge::East | ResizeEdge::NorthEast | ResizeEdge::SouthEast => {
                let min_right = left.saturating_add(min_s).min(b.right);
                right = right.saturating_add(dx).clamp(min_right, b.right);
            }
            ResizeEdge::North | ResizeEdge::South => {}
        }
        match edge {
            ResizeEdge::North | ResizeEdge::NorthWest | ResizeEdge::NorthEast => {
                let max_top = bottom.saturating_sub(min_s).max(b.top);
                top = top.saturating_add(dy).clamp(b.top, max_top);
            }
            ResizeEdge::South | ResizeEdge::SouthWest | ResizeEdge::SouthEast => {
                let min_bottom = top.saturating_add(min_s).min(b.bottom);
                bottom = bottom.saturating_add(dy).clamp(min_bottom, b.bottom);
            }
            ResizeEdge::East | ResizeEdge::West => {}
        }

        Self {
            left,
            top,
            right,
            bottom,
        }
    }
}

impl CapturedMonitor {
    #[must_use]
    pub fn rect(&self) -> SelectionRect {
        SelectionRect::new(
            self.origin_x,
            self.origin_y,
            self.origin_x.saturating_add(self.width as i32),
            self.origin_y.saturating_add(self.height as i32),
        )
    }
}

impl VirtualCanvas {
    /// Builds a [`VirtualCanvas`] and computes the exact union bounds across all monitors.
    #[must_use]
    pub fn from_monitors(monitors: Vec<CapturedMonitor>) -> Self {
        if monitors.is_empty() {
            return Self {
                monitors,
                virtual_left: 0,
                virtual_top: 0,
                virtual_right: 0,
                virtual_bottom: 0,
            };
        }
        let mut left = i32::MAX;
        let mut top = i32::MAX;
        let mut right = i32::MIN;
        let mut bottom = i32::MIN;
        for m in &monitors {
            left = left.min(m.origin_x);
            top = top.min(m.origin_y);
            right = right.max(m.origin_x.saturating_add(m.width as i32));
            bottom = bottom.max(m.origin_y.saturating_add(m.height as i32));
        }
        Self {
            monitors,
            virtual_left: left,
            virtual_top: top,
            virtual_right: right,
            virtual_bottom: bottom,
        }
    }

    #[must_use]
    pub fn bounds(&self) -> SelectionRect {
        SelectionRect::new(
            self.virtual_left,
            self.virtual_top,
            self.virtual_right,
            self.virtual_bottom,
        )
    }

    /// Finds the monitor containing virtual physical coordinate `(vx, vy)`.
    #[must_use]
    pub fn monitor_at(&self, vx: i32, vy: i32) -> Option<&CapturedMonitor> {
        self.monitors
            .iter()
            .find(|m| m.rect().contains_point(vx, vy))
    }

    /// Reads the pixel at virtual physical coordinate `(vx, vy)` across any monitor.
    #[must_use]
    pub fn pixel_at(&self, vx: i32, vy: i32) -> Option<[u8; 4]> {
        let mon = self.monitor_at(vx, vy)?;
        let lx = (vx - mon.origin_x) as u32;
        let ly = (vy - mon.origin_y) as u32;
        mon.image.pixel_at(lx, ly)
    }

    /// Stitches and crops an arbitrary virtual-coordinate rectangle across one or more monitors.
    ///
    /// Supports negative origins (monitors left/above primary) and heterogeneous monitor sizes.
    #[must_use]
    pub fn crop_rect(&self, rect: &SelectionRect) -> Option<RgbaBuffer> {
        let clipped = rect.normalized().clamp_to_bounds(self.bounds());
        let width = clipped.width();
        let height = clipped.height();
        if width == 0 || height == 0 {
            return None;
        }

        let mut out = RgbaBuffer::new_filled(width, height, [0, 0, 0, 255]);
        let dst_stride = (width as usize) * 4;

        for mon in &self.monitors {
            let mrect = mon.rect();
            let ix_left = clipped.left.max(mrect.left);
            let ix_top = clipped.top.max(mrect.top);
            let ix_right = clipped.right.min(mrect.right);
            let ix_bottom = clipped.bottom.min(mrect.bottom);
            if ix_left >= ix_right || ix_top >= ix_bottom {
                continue;
            }

            let copy_w = (ix_right - ix_left) as usize;
            let copy_h = (ix_bottom - ix_top) as usize;
            let src_x = (ix_left - mrect.left) as usize;
            let src_y = (ix_top - mrect.top) as usize;
            let dst_x = (ix_left - clipped.left) as usize;
            let dst_y = (ix_top - clipped.top) as usize;
            let src_stride = (mon.image.width as usize) * 4;
            let row_bytes = copy_w * 4;

            for row in 0..copy_h {
                let s_off = (src_y + row) * src_stride + src_x * 4;
                let d_off = (dst_y + row) * dst_stride + dst_x * 4;
                if s_off + row_bytes <= mon.image.pixels.len()
                    && d_off + row_bytes <= out.pixels.len()
                {
                    out.pixels[d_off..d_off + row_bytes]
                        .copy_from_slice(&mon.image.pixels[s_off..s_off + row_bytes]);
                }
            }
        }

        Some(out)
    }

    /// Samples an eyedropper color and 16x16 pixel magnifier grid at virtual coordinate `(vx, vy)`.
    #[must_use]
    pub fn sample_eyedropper(&self, vx: i32, vy: i32) -> Option<EyedropperSample> {
        let center_rgba = self.pixel_at(vx, vy)?;
        let radius = 8i32;
        let grid_size = 16u32;
        let mut pixels = Vec::with_capacity(16 * 16);
        for dy in -radius..radius {
            for dx in -radius..radius {
                let rgba = self.pixel_at(vx + dx, vy + dy).unwrap_or([0, 0, 0, 0]);
                pixels.push(rgba);
            }
        }
        let (hex, rgb_text) = format_hex_rgb(center_rgba);
        let grid = MagnifierSample {
            grid_size,
            pixels,
            center_rgba,
            hex: hex.clone(),
            rgb_text: rgb_text.clone(),
            center_x: vx,
            center_y: vy,
        };
        Some(EyedropperSample {
            vx,
            vy,
            rgba: center_rgba,
            hex,
            rgb_text,
            grid,
        })
    }
}
