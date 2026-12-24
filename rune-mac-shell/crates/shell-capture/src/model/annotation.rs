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

    /// Returns a shared reference to the item's [`AnnotationStyle`] when this variant carries one.
    #[must_use]
    pub fn style(&self) -> Option<&AnnotationStyle> {
        match self {
            Self::Arrow { style, .. }
            | Self::Polyline { style, .. }
            | Self::Freehand { style, .. }
            | Self::Line { style, .. }
            | Self::Rectangle { style, .. }
            | Self::Ellipse { style, .. }
            | Self::StepMarker { style, .. }
            | Self::Text { style, .. }
            | Self::Watermark { style, .. }
            | Self::Highlighter { style, .. } => Some(style),
            Self::Spotlight { .. }
            | Self::Mosaic { .. }
            | Self::Blur { .. }
            | Self::SolidRedact { .. }
            | Self::Magnifier { .. } => None,
        }
    }

    /// Returns a mutable reference to the item's [`AnnotationStyle`] when this variant carries one.
    pub fn style_mut(&mut self) -> Option<&mut AnnotationStyle> {
        match self {
            Self::Arrow { style, .. }
            | Self::Polyline { style, .. }
            | Self::Freehand { style, .. }
            | Self::Line { style, .. }
            | Self::Rectangle { style, .. }
            | Self::Ellipse { style, .. }
            | Self::StepMarker { style, .. }
            | Self::Text { style, .. }
            | Self::Watermark { style, .. }
            | Self::Highlighter { style, .. } => Some(style),
            Self::Spotlight { .. }
            | Self::Mosaic { .. }
            | Self::Blur { .. }
            | Self::SolidRedact { .. }
            | Self::Magnifier { .. } => None,
        }
    }

    /// Returns the primary display color of this annotation when color editing applies.
    #[must_use]
    pub fn primary_color(&self) -> Option<RgbaColor> {
        if let Some(style) = self.style() {
            return Some(style.color);
        }
        match self {
            Self::SolidRedact { color, .. } => Some(*color),
            _ => None,
        }
    }

    /// Updates the annotation's primary color while preserving variant-specific alpha semantics
    /// (opaque redaction for `SolidRedact`; fill/highlighter/watermark opacity live in renderers).
    pub fn set_primary_color(&mut self, color: RgbaColor) -> bool {
        if let Some(style) = self.style_mut() {
            if style.color == color {
                return false;
            }
            style.color = color;
            return true;
        }
        if let Self::SolidRedact { color: c, .. } = self {
            let opaque = RgbaColor::rgb(color.r, color.g, color.b);
            if *c == opaque {
                return false;
            }
            *c = opaque;
            return true;
        }
        false
    }

    /// Updates both physical `stroke_width` and `font_size` on styled annotations (covering vector
    /// strokes, highlighter width, text font size, watermark size, and step-marker badge radius).
    pub fn set_stroke_and_font_size(&mut self, stroke_width: f32, font_size: f32) -> bool {
        let Some(style) = self.style_mut() else {
            return false;
        };
        let next_sw = stroke_width.clamp(1.0, 64.0);
        let next_fs = font_size.clamp(10.0, 96.0);
        let changed = (style.stroke_width - next_sw).abs() > f32::EPSILON
            || (style.font_size - next_fs).abs() > f32::EPSILON;
        if changed {
            style.stroke_width = next_sw;
            style.font_size = next_fs;
        }
        changed
    }

    /// Toggles fill mode for closed shape annotations (`Rectangle` / `Ellipse`).
    pub fn set_filled(&mut self, filled: bool) -> bool {
        match self {
            Self::Rectangle { style, .. } | Self::Ellipse { style, .. } => {
                if style.filled == filled {
                    return false;
                }
                style.filled = filled;
                true
            }
            _ => false,
        }
    }

    /// Updates the physical corner radius for `Rectangle` annotations.
    pub fn set_corner_radius(&mut self, corner_radius: f32) -> bool {
        let Self::Rectangle { style, .. } = self else {
            return false;
        };
        let next = corner_radius.max(0.0);
        if (style.corner_radius - next).abs() <= f32::EPSILON {
            return false;
        }
        style.corner_radius = next;
        true
    }

    /// Updates the head/shaft variant (`0..=6`) for `Arrow` annotations.
    pub fn set_arrow_style(&mut self, arrow_style: u8) -> bool {
        let Self::Arrow { style, .. } = self else {
            return false;
        };
        let next = arrow_style.min(6);
        if style.arrow_style == next {
            return false;
        }
        style.arrow_style = next;
        true
    }

    /// Updates the dash pattern (`0..=4`) for stroke-dashed shape/line annotations.
    pub fn set_line_style(&mut self, line_style: u8) -> bool {
        match self {
            Self::Rectangle { style, .. }
            | Self::Ellipse { style, .. }
            | Self::Arrow { style, .. }
            | Self::Line { style, .. }
            | Self::Polyline { style, .. } => {
                let next = line_style.min(4);
                if style.line_style == next {
                    return false;
                }
                style.line_style = next;
                true
            }
            _ => false,
        }
    }

    /// Updates the numbering format (`0..=4`) for `StepMarker` annotations.
    pub fn set_marker_style(&mut self, marker_style: u8) -> bool {
        let Self::StepMarker { style, .. } = self else {
            return false;
        };
        let next = marker_style.min(4);
        if style.marker_style == next {
            return false;
        }
        style.marker_style = next;
        true
    }

    /// Updates the effect-strength parameter appropriate for `Mosaic`, `Blur`, `Spotlight`,
    /// `Magnifier`, or `Watermark` annotations.
    pub fn set_effect_params(
        &mut self,
        mosaic_block: u32,
        blur_radius: u32,
        spotlight_dim: f32,
        magnifier_zoom: f32,
        watermark_opacity: f32,
    ) -> bool {
        match self {
            Self::Mosaic { block_size, .. } => {
                let next = mosaic_block.clamp(2, 128);
                if *block_size == next {
                    return false;
                }
                *block_size = next;
                true
            }
            Self::Blur { radius, .. } => {
                let next = blur_radius.clamp(2, 32);
                if *radius == next {
                    return false;
                }
                *radius = next;
                true
            }
            Self::Spotlight { dim_opacity, .. } => {
                let next = spotlight_dim.clamp(0.05, 0.92);
                if (*dim_opacity - next).abs() <= f32::EPSILON {
                    return false;
                }
                *dim_opacity = next;
                true
            }
            Self::Magnifier { zoom, .. } => {
                let next = magnifier_zoom.clamp(1.1, 12.0);
                if (*zoom - next).abs() <= f32::EPSILON {
                    return false;
                }
                *zoom = next;
                true
            }
            Self::Watermark { style, .. } => {
                let next = watermark_opacity.clamp(0.05, 0.90);
                if (style.watermark_opacity - next).abs() <= f32::EPSILON {
                    return false;
                }
                style.watermark_opacity = next;
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_style_mutators_update_supported_variants_and_ignore_unsupported_ones() {
        let mut rect = AnnotationItem::Rectangle {
            id: 1,
            rect: RectF::new(10.0, 20.0, 100.0, 60.0),
            style: AnnotationStyle::default(),
        };
        assert_eq!(rect.primary_color(), Some(RgbaColor::MACOS_RED));
        assert!(rect.set_primary_color(RgbaColor::MACOS_BLUE));
        assert!(!rect.set_primary_color(RgbaColor::MACOS_BLUE));
        assert!(rect.set_stroke_and_font_size(6.0, 26.0));
        assert!(!rect.set_stroke_and_font_size(6.0, 26.0));
        assert!(rect.set_filled(true));
        assert!(rect.set_corner_radius(16.0));
        assert!(rect.set_line_style(2));
        assert!(!rect.set_arrow_style(3));
        assert!(!rect.set_marker_style(2));
        assert!(!rect.set_effect_params(16, 12, 0.6, 2.5, 0.5));
        let st = rect.style().expect("rect has style");
        assert_eq!(st.color, RgbaColor::MACOS_BLUE);
        assert_eq!(st.stroke_width, 6.0);
        assert!(st.filled);
        assert_eq!(st.corner_radius, 16.0);
        assert_eq!(st.line_style, 2);

        let mut arrow = AnnotationItem::Arrow {
            id: 2,
            start: PointF::new(0.0, 0.0),
            end: PointF::new(50.0, 50.0),
            style: AnnotationStyle::default(),
        };
        assert!(arrow.set_arrow_style(4));
        assert!(arrow.set_line_style(1));
        assert!(!arrow.set_filled(true));
        assert_eq!(arrow.style().unwrap().arrow_style, 4);
        assert_eq!(arrow.style().unwrap().line_style, 1);

        let mut step = AnnotationItem::StepMarker {
            id: 3,
            center: PointF::new(20.0, 20.0),
            number: 1,
            style: AnnotationStyle::default(),
        };
        assert!(step.set_marker_style(3));
        assert!(step.set_stroke_and_font_size(6.0, 26.0));
        assert_eq!(step.style().unwrap().marker_style, 3);
        assert_eq!(step.style().unwrap().font_size, 26.0);

        let mut redact = AnnotationItem::SolidRedact {
            id: 4,
            rect: RectF::new(0.0, 0.0, 40.0, 20.0),
            color: RgbaColor::BLACK,
        };
        assert!(redact.set_primary_color(RgbaColor::rgba(10, 20, 30, 100)));
        assert_eq!(redact.primary_color(), Some(RgbaColor::rgb(10, 20, 30)));
        assert!(!redact.set_stroke_and_font_size(6.0, 26.0));
    }

    #[test]
    fn effect_param_mutator_updates_all_effect_and_watermark_items() {
        let mut mosaic = AnnotationItem::Mosaic {
            id: 1,
            rect: RectF::new(0.0, 0.0, 50.0, 50.0),
            block_size: 12,
        };
        assert!(mosaic.set_effect_params(20, 14, 0.7, 3.0, 0.6));
        assert_eq!(
            mosaic,
            AnnotationItem::Mosaic {
                id: 1,
                rect: RectF::new(0.0, 0.0, 50.0, 50.0),
                block_size: 20,
            }
        );

        let mut blur = AnnotationItem::Blur {
            id: 2,
            rect: RectF::new(0.0, 0.0, 50.0, 50.0),
            radius: 10,
        };
        assert!(blur.set_effect_params(20, 18, 0.7, 3.0, 0.6));
        assert!(matches!(blur, AnnotationItem::Blur { radius: 18, .. }));

        let mut spot = AnnotationItem::Spotlight {
            id: 3,
            rect: RectF::new(0.0, 0.0, 50.0, 50.0),
            dim_opacity: 0.55,
        };
        assert!(spot.set_effect_params(20, 18, 0.8, 3.0, 0.6));
        assert!(matches!(
            spot,
            AnnotationItem::Spotlight { dim_opacity, .. } if (dim_opacity - 0.8).abs() < 1e-4
        ));

        let mut mag = AnnotationItem::Magnifier {
            id: 4,
            center: PointF::new(30.0, 30.0),
            radius: 24.0,
            zoom: 2.0,
            source_offset: PointF::new(0.0, 0.0),
        };
        assert!(mag.set_effect_params(20, 18, 0.8, 3.5, 0.6));
        assert!(matches!(
            mag,
            AnnotationItem::Magnifier { zoom, .. } if (zoom - 3.5).abs() < 1e-4
        ));

        let mut wm = AnnotationItem::Watermark {
            id: 5,
            text: "CONFIDENTIAL".to_owned(),
            offset: PointF::new(0.0, 0.0),
            style: AnnotationStyle::default(),
        };
        assert!(wm.set_effect_params(20, 18, 0.8, 3.5, 0.65));
        assert!((wm.style().unwrap().watermark_opacity - 0.65).abs() < 1e-4);
    }
}
