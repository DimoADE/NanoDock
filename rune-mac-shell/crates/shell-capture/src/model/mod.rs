pub mod annotation;
pub mod canvas;
pub mod history;
pub mod ocr;

pub use annotation::{AnnotationItem, AnnotationStyle, AnnotationTool, PointF, RectF, RgbaColor};
pub use canvas::{
    CapturedMonitor, EyedropperSample, MagnifierSample, ResizeEdge, RgbaBuffer, SelectionRect,
    VirtualCanvas,
};
pub use history::{
    ExportFormat, ExportOptions, HistoryEntryMeta, HistoryMediaKind, HistoryRecord,
};
pub use ocr::{OcrError, OcrLanguageInfo, OcrLine, OcrResult, OcrWord};
