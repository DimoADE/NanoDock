//! Pure declarative Intermediate Representation (IR) for `rune-mac-shell` desktop widgets.
//!
//! Strictly dependency-minimal (`serde` only, `#![forbid(unsafe_code)]`), isolating the
//! sandboxed `crates.io` `rune` VM (`shell-widgets`) from the UI renderer (`shell-ui`).

#![forbid(unsafe_code)]
#![cfg_attr(not(test), warn(clippy::too_many_lines))]

pub mod diagnostics;
pub mod node;
pub mod size;
pub mod style;
pub mod symbols;

pub use diagnostics::{
    StackFrame, TrapKind, UiAuditIssue, UiAuditKind, WidgetAuditReport, WidgetCompileError,
    WidgetDevAction, WidgetDevOverride, WidgetDevSnapshot, WidgetDiagnosticLevel,
    WidgetHealthState, WidgetLogEntry, WidgetRuntimeTrap, WidgetStressKind,
};
pub use node::{
    CallbackToken, KeyedWidgetNode, MAX_WIDGET_CHART_ITEMS, MAX_WIDGET_CHILDREN_PER_CONTAINER,
    MAX_WIDGET_IR_DEPTH, MAX_WIDGET_IR_TOTAL_NODES, MAX_WIDGET_STRING_BYTES, WidgetManifest,
    WidgetNode, WidgetTree,
};
pub use size::{WidgetAppearancePolicy, WidgetCardStyle, WidgetRenderMode, WidgetSize};
pub use style::{CrossAlign, FontRole, SemanticRole, WidgetBackground, WidgetCategory};
pub use symbols::{SfSymbol, contains_forbidden_emoji};

/// Lowercases a trimmed ASCII identifier into a 32-byte stack buffer without heap allocation.
/// Returns `None` if the trimmed input exceeds 32 bytes or contains non-ASCII bytes.
#[inline]
pub(crate) fn ascii_lower_stack<'a>(raw: &str, buf: &'a mut [u8; 32]) -> Option<&'a str> {
    let trimmed = raw.trim().as_bytes();
    if trimmed.len() > buf.len() || !trimmed.is_ascii() {
        return None;
    }
    for (dst, &src) in buf.iter_mut().zip(trimmed.iter()) {
        *dst = src.to_ascii_lowercase();
    }
    std::str::from_utf8(&buf[..trimmed.len()]).ok()
}
