//! Shared pure-data DTOs rendered by both `shell-ui` popovers (Notification Center,
//! Widget Gallery, Stack Editor) and Layer 3 `feat-widgets`.

use shell_widget_ir::{UiAuditIssue, WidgetCategory, WidgetHealthState, WidgetSize, WidgetTree};

/// Renderable state for one mounted widget script inside a card, Smart Stack, or NC slot.
#[derive(Clone, Debug, PartialEq)]
pub struct DesktopWidgetItemView {
    pub instance_id: u64,
    pub widget_id: String,
    pub display_name: String,
    pub enabled: bool,
    pub tree: Option<WidgetTree>,
    pub health: WidgetHealthState,
    pub ui_issues: Vec<UiAuditIssue>,
}

/// Metadata descriptor rendered inside the macOS-style Widget Gallery & Edit Stack picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WidgetGalleryTemplate {
    pub widget_id: String,
    pub display_name: String,
    pub description: String,
    pub category: WidgetCategory,
    pub supported_sizes: Vec<WidgetSize>,
    pub default_size: WidgetSize,
    pub builtin: bool,
}
