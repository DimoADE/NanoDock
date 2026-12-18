use serde::{Deserialize, Serialize};

/// 2D point in annotation canvas pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct PointF {
    pub x: f32,
    pub y: f32,
}

impl PointF {
    #[must_use]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    #[must_use]
    pub fn translated(self, dx: f32, dy: f32) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
        }
    }
}

/// 2D rectangle in annotation canvas pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl RectF {
    #[must_use]
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    #[must_use]
    pub fn from_points(a: PointF, b: PointF) -> Self {
        let x0 = a.x.min(b.x);
        let y0 = a.y.min(b.y);
        let x1 = a.x.max(b.x);
        let y1 = a.y.max(b.y);
        Self {
            x: x0,
            y: y0,
            width: x1 - x0,
            height: y1 - y0,
        }
    }

    #[must_use]
    pub fn normalized(self) -> Self {
        let (x, w) = if self.width < 0.0 {
            (self.x + self.width, -self.width)
        } else {
            (self.x, self.width)
        };
        let (y, h) = if self.height < 0.0 {
            (self.y + self.height, -self.height)
        } else {
            (self.y, self.height)
        };
        Self {
            x,
            y,
            width: w,
            height: h,
        }
    }

    #[must_use]
    pub fn right(self) -> f32 {
        let n = self.normalized();
        n.x + n.width
    }

    #[must_use]
    pub fn bottom(self) -> f32 {
        let n = self.normalized();
        n.y + n.height
    }

    #[must_use]
    pub fn contains(self, px: f32, py: f32) -> bool {
        let n = self.normalized();
        px >= n.x && px <= n.x + n.width && py >= n.y && py <= n.y + n.height
    }

    #[must_use]
    pub fn translated(self, dx: f32, dy: f32) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            width: self.width,
            height: self.height,
        }
    }
}

/// Serializable RGBA8 color with macOS palette presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RgbaColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl RgbaColor {
    pub const MACOS_RED: Self = Self::rgb(255, 59, 48);
    pub const MACOS_ORANGE: Self = Self::rgb(255, 149, 0);
    pub const MACOS_YELLOW: Self = Self::rgb(255, 204, 0);
    pub const MACOS_GREEN: Self = Self::rgb(52, 199, 89);
    pub const MACOS_BLUE: Self = Self::rgb(0, 122, 255);
    pub const MACOS_PURPLE: Self = Self::rgb(175, 82, 222);
    pub const MACOS_PINK: Self = Self::rgb(255, 45, 85);
    pub const WHITE: Self = Self::rgb(255, 255, 255);
    pub const BLACK: Self = Self::rgb(28, 28, 30);

    pub const MACOS_PALETTE: [Self; 9] = [
        Self::MACOS_RED,
        Self::MACOS_ORANGE,
        Self::MACOS_YELLOW,
        Self::MACOS_GREEN,
        Self::MACOS_BLUE,
        Self::MACOS_PURPLE,
        Self::MACOS_PINK,
        Self::WHITE,
        Self::BLACK,
    ];

    #[must_use]
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    #[must_use]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    #[must_use]
    pub fn with_alpha(self, a: u8) -> Self {
        Self { a, ..self }
    }

    #[must_use]
    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    #[must_use]
    pub fn to_hex_rgba(self) -> String {
        format!("#{:02X}{:02X}{:02X}{:02X}", self.r, self.g, self.b, self.a)
    }
}

impl Default for RgbaColor {
    fn default() -> Self {
        Self::MACOS_RED
    }
}

/// Interactive annotation & editing tools supported by NanoShot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AnnotationTool {
    Select,
    Arrow,
    Polyline,
    Freehand,
    Line,
    Rectangle,
    Ellipse,
    StepMarker,
    Text,
    Watermark,
    Highlighter,
    Spotlight,
    Mosaic,
    Blur,
    SolidRedact,
    Magnifier,
    Eraser,
}

/// Shared visual style attributes for non-destructive annotations.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AnnotationStyle {
    pub color: RgbaColor,
    pub stroke_width: f32,
    pub filled: bool,
    pub fill_opacity: f32,
    pub font_size: f32,
    pub text_bubble: bool,
    pub mosaic_block: u32,
    pub spotlight_dim: f32,
    pub magnifier_zoom: f32,
    /// Corner radius in pixels for `Rectangle` (`0.0` = sharp, up to capsule).
    pub corner_radius: f32,
    /// Arrow head variant (`0..=6`, matching RustPin's 7 arrow styles).
    pub arrow_style: u8,
    /// Stroke dash pattern (`0` solid, `1` dashed, `2` dotted, `3` dash-dot, `4` dash-dot-dot).
    pub line_style: u8,
    /// Step marker numbering format (`0` `1`, `1` `①`, `2` `a`, `3` `A`, `4` `I`).
    pub marker_style: u8,
    /// Gaussian blur radius in pixels for `Blur`.
    pub blur_radius: u32,
    /// Diagonal watermark angle in degrees (default `-30.0`).
    pub watermark_angle_deg: f32,
    /// Diagonal watermark tile spacing in pixels (default `160.0`).
    pub watermark_spacing: f32,
    /// Watermark opacity (`0.05..=0.9`, default `0.24`).
    pub watermark_opacity: f32,
}

impl Default for AnnotationStyle {
    fn default() -> Self {
        Self {
            color: RgbaColor::MACOS_RED,
            stroke_width: 3.5,
            filled: false,
            fill_opacity: 0.22,
            font_size: 20.0,
            text_bubble: true,
            mosaic_block: 12,
            spotlight_dim: 0.55,
            magnifier_zoom: 2.0,
            corner_radius: 0.0,
            arrow_style: 0,
            line_style: 0,
            marker_style: 0,
            blur_radius: 10,
            watermark_angle_deg: -30.0,
            watermark_spacing: 160.0,
            watermark_opacity: 0.24,
        }
    }
}

/// Non-destructive vector/effect annotation node with a unique document `id`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AnnotationItem {
    Arrow {
        id: u64,
        start: PointF,
        end: PointF,
        style: AnnotationStyle,
    },
    Polyline {
        id: u64,
        points: Vec<PointF>,
        style: AnnotationStyle,
    },
    Freehand {
        id: u64,
        points: Vec<PointF>,
        style: AnnotationStyle,
    },
    Line {
        id: u64,
        start: PointF,
        end: PointF,
        style: AnnotationStyle,
    },
    Rectangle {
        id: u64,
        rect: RectF,
        style: AnnotationStyle,
    },
    Ellipse {
        id: u64,
        rect: RectF,
        style: AnnotationStyle,
    },
    StepMarker {
        id: u64,
        center: PointF,
        number: u32,
        style: AnnotationStyle,
    },
    Text {
        id: u64,
        origin: PointF,
        content: String,
        style: AnnotationStyle,
    },
    Watermark {
        id: u64,
        text: String,
        offset: PointF,
        style: AnnotationStyle,
    },
    Highlighter {
        id: u64,
        points: Vec<PointF>,
        style: AnnotationStyle,
    },
    Spotlight {
        id: u64,
        rect: RectF,
        dim_opacity: f32,
    },
    Mosaic {
        id: u64,
        rect: RectF,
        block_size: u32,
    },
    Blur {
        id: u64,
        rect: RectF,
        radius: u32,
    },
    SolidRedact {
        id: u64,
        rect: RectF,
        color: RgbaColor,
    },
    Magnifier {
        id: u64,
        center: PointF,
        radius: f32,
        zoom: f32,
        source_offset: PointF,
    },
}

impl AnnotationItem {
    #[must_use]
    pub fn id(&self) -> u64 {
        match self {
            Self::Arrow { id, .. }
            | Self::Polyline { id, .. }
            | Self::Freehand { id, .. }
            | Self::Line { id, .. }
            | Self::Rectangle { id, .. }
            | Self::Ellipse { id, .. }
            | Self::StepMarker { id, .. }
            | Self::Text { id, .. }
            | Self::Watermark { id, .. }
            | Self::Highlighter { id, .. }
            | Self::Spotlight { id, .. }
            | Self::Mosaic { id, .. }
            | Self::Blur { id, .. }
            | Self::SolidRedact { id, .. }
            | Self::Magnifier { id, .. } => *id,
        }
    }

    pub fn set_id(&mut self, new_id: u64) {
        match self {
            Self::Arrow { id, .. }
            | Self::Polyline { id, .. }
            | Self::Freehand { id, .. }
            | Self::Line { id, .. }
            | Self::Rectangle { id, .. }
            | Self::Ellipse { id, .. }
            | Self::StepMarker { id, .. }
            | Self::Text { id, .. }
            | Self::Watermark { id, .. }
            | Self::Highlighter { id, .. }
            | Self::Spotlight { id, .. }
            | Self::Mosaic { id, .. }
            | Self::Blur { id, .. }
            | Self::SolidRedact { id, .. }
            | Self::Magnifier { id, .. } => *id = new_id,
        }
    }

    #[must_use]
    pub fn tool(&self) -> AnnotationTool {
        match self {
            Self::Arrow { .. } => AnnotationTool::Arrow,
            Self::Polyline { .. } => AnnotationTool::Polyline,
            Self::Freehand { .. } => AnnotationTool::Freehand,
            Self::Line { .. } => AnnotationTool::Line,
            Self::Rectangle { .. } => AnnotationTool::Rectangle,
            Self::Ellipse { .. } => AnnotationTool::Ellipse,
            Self::StepMarker { .. } => AnnotationTool::StepMarker,
            Self::Text { .. } => AnnotationTool::Text,
            Self::Watermark { .. } => AnnotationTool::Watermark,
            Self::Highlighter { .. } => AnnotationTool::Highlighter,
            Self::Spotlight { .. } => AnnotationTool::Spotlight,
            Self::Mosaic { .. } => AnnotationTool::Mosaic,
            Self::Blur { .. } => AnnotationTool::Blur,
            Self::SolidRedact { .. } => AnnotationTool::SolidRedact,
            Self::Magnifier { .. } => AnnotationTool::Magnifier,
        }
    }

    /// Translates the annotation in place by `(dx, dy)` for interactive drag-move re-editing.
    pub fn translate(&mut self, dx: f32, dy: f32) {
        match self {
            Self::Arrow { start, end, .. } | Self::Line { start, end, .. } => {
                *start = start.translated(dx, dy);
                *end = end.translated(dx, dy);
            }
            Self::Polyline { points, .. }
            | Self::Freehand { points, .. }
            | Self::Highlighter { points, .. } => {
                for p in points {
                    *p = p.translated(dx, dy);
                }
            }
            Self::Rectangle { rect, .. }
            | Self::Ellipse { rect, .. }
            | Self::Spotlight { rect, .. }
            | Self::Mosaic { rect, .. }
            | Self::Blur { rect, .. }
            | Self::SolidRedact { rect, .. } => {
                *rect = rect.translated(dx, dy);
            }
            Self::StepMarker { center, .. } | Self::Magnifier { center, .. } => {
                *center = center.translated(dx, dy);
            }
            Self::Text { origin, .. } => {
                *origin = origin.translated(dx, dy);
            }
            Self::Watermark { offset, .. } => {
                *offset = offset.translated(dx, dy);
            }
        }
    }
}
