//! Localized display-name and default `DesktopWidgetItemView` helpers.

use nano_i18n::UiLocale;
use shell_widget_ir::WidgetHealthState;

use crate::ui::DesktopWidgetItemView;

pub(crate) fn localized_widget_display_name(
    widget_id: &str,
    manifest_name: Option<&str>,
    locale: UiLocale,
) -> String {
    if let Some((name, _)) = shell_widgets::localize_builtin_widget_meta(widget_id, locale.code()) {
        return name.to_string();
    }
    manifest_name
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| widget_id.to_string())
}

pub(crate) fn default_item_view_with_locale(
    instance_id: u64,
    widget_id: &str,
    locale: UiLocale,
) -> DesktopWidgetItemView {
    let fallback_title = widget_id
        .split(['_', '-'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(c) => format!("{}{}", c.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    let display_name = localized_widget_display_name(
        widget_id,
        (!fallback_title.is_empty()).then_some(fallback_title.as_str()),
        locale,
    );
    DesktopWidgetItemView {
        instance_id,
        widget_id: widget_id.to_string(),
        display_name,
        enabled: true,
        tree: None,
        health: WidgetHealthState::Ok { render_us: 0 },
        ui_issues: Vec::new(),
    }
}
