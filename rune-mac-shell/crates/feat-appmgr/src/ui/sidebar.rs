//! Streamlined 184 DIP macOS Tahoe Liquid Glass sidebar with strictly 4 primary
//! navigation items (`Apps`, `Startup`, `Privacy`, `Quarantine`) and pinned `Settings` footer.

use macos_kit::MacTheme;
use macos_kit::chrome::{MacSidebar, MacSidebarItem, SidebarPresentationMode, SidebarRowDensity};
use macos_kit::icons::MacIcon;
use rune::{Color, El, TextStyle, col, el, icon, row, text};
use shell_ui::colors::{FilesColors, MonitorPalette};

use super::i18n::app_mgr_strings;
use super::model::{APPMGR_SIDEBAR_WIDTH_DIP, AppMgrNav};
use super::state::NanoAppManagerState;

/// Builds the full-height left navigation sidebar for NanoAppManager.
pub fn build_sidebar(
    state: &NanoAppManagerState,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> El {
    let s = app_mgr_strings(state.locale);
    let mode = if state.tiled_sidebar {
        SidebarPresentationMode::EdgeToEdge
    } else {
        SidebarPresentationMode::FloatingGlass
    };

    let apps_badge = Some(state.apps.len().to_string());
    let startup_cnt = state.enabled_startup_count();
    let startup_badge = (startup_cnt > 0).then(|| startup_cnt.to_string());
    let quarantine_badge = (!state.quarantine.is_empty()).then(|| state.quarantine.len().to_string());

    let privacy_alert = build_privacy_trailing(state, s.badge_live, mon);

    let mut sb = MacSidebar::new()
        .key("appmgr-sidebar")
        .width(APPMGR_SIDEBAR_WIDTH_DIP)
        .mode(mode)
        .floating_surface(shell_ui::win_controls::settings_floating_sidebar_surface)
        .edge_surface(shell_ui::win_controls::settings_tiled_sidebar_surface)
        .density(SidebarRowDensity::Medium)
        .window_active(state.window_active)
        .top_inset(14.0)
        .header_window_drag(true)
        .header(build_sidebar_brand_header(s.window_title, theme));

    sb = sb
        .item(nav_item(
            "appmgr-nav-apps",
            s.nav_apps,
            &MacIcon::APP_BADGE,
            AppMgrNav::Apps,
            apps_badge,
            None,
            state,
        ))
        .item(nav_item(
            "appmgr-nav-startup",
            s.nav_startup,
            &MacIcon::ROCKET_STARTUP,
            AppMgrNav::Startup,
            startup_badge,
            None,
            state,
        ))
        .item(nav_item(
            "appmgr-nav-privacy",
            s.nav_privacy,
            &MacIcon::SHIELD_PRIVACY,
            AppMgrNav::Privacy,
            None,
            privacy_alert,
            state,
        ))
        .item(nav_item(
            "appmgr-nav-quarantine",
            s.nav_quarantine,
            &MacIcon::ARROW_COUNTERCLOCKWISE,
            AppMgrNav::Quarantine,
            quarantine_badge,
            None,
            state,
        ))
        .footer(build_settings_footer(state, s.nav_settings, theme, colors));

    sb.build(theme).h_full().min_h(0.0)
}

fn build_sidebar_brand_header(title: &'static str, theme: &MacTheme) -> El {
    row()
        .key("appmgr-sidebar-brand")
        .w_full()
        .h(26.0)
        .px(4.0)
        .gap(7.0)
        .center_y()
        .window_drag()
        .child(
            el().size(20.0, 20.0)
                .radius(6.0)
                .continuous_corners()
                .fill(theme.accent_color().alpha(if theme.dark { 0.24 } else { 0.14 }))
                .center()
                .child(icon(&MacIcon::APP_BADGE, 12.0).color(theme.accent_color()).a11y_hidden()),
        )
        .child(
            text(title)
                .font(TextStyle::new(13.0, 660.0))
                .color(theme.palette().label_primary)
                .truncate(),
        )
}

fn build_privacy_trailing(
    state: &NanoAppManagerState,
    live_label: &'static str,
    mon: &MonitorPalette,
) -> Option<El> {
    let alerts = state.privacy_alert_count();
    if alerts == 0 {
        return None;
    }
    let badge_text = if state.has_live_privacy() {
        live_label.to_owned()
    } else {
        alerts.to_string()
    };
    Some(
        row()
            .h(17.0)
            .px(6.0)
            .radius(8.5)
            .fill(mon.high_load_bg)
            .center()
            .child(
                text(badge_text)
                    .font(TextStyle::new(10.0, 640.0))
                    .color(mon.high_load_red),
            ),
    )
}

fn nav_item(
    key: &'static str,
    label: &'static str,
    glyph: &'static rune::Icon,
    target: AppMgrNav,
    badge: Option<String>,
    trailing: Option<El>,
    state: &NanoAppManagerState,
) -> MacSidebarItem {
    let mut item = MacSidebarItem::new(key, label)
        .icon(glyph)
        .selected(state.nav == target)
        .window_active(state.window_active)
        .on_select(move |st: &mut NanoAppManagerState| st.select_nav(target));
    if let Some(b) = badge {
        item = item.badge(b);
    }
    if let Some(tr) = trailing {
        item = item.trailing(tr);
    }
    item
}

fn build_settings_footer(
    state: &NanoAppManagerState,
    label: &'static str,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let p = theme.palette();
    let active = state.nav == AppMgrNav::Settings;
    let bg = if active { colors.status_pill_bg } else { Color::TRANSPARENT };
    let fg = if active { theme.accent_color() } else { p.label_primary };
    let ic_fg = if active { theme.accent_color() } else { p.label_secondary };

    col()
        .key("appmgr-sidebar-settings-wrap")
        .w_full()
        .gap(6.0)
        .child(
            el().w_full()
                .h(theme.hairline_dip())
                .fill(colors.hairline)
                .a11y_hidden(),
        )
        .child(
            row()
                .key("appmgr-nav-settings")
                .role("button")
                .label(label)
                .w_full()
                .h(30.0)
                .px(8.0)
                .gap(8.0)
                .radius(8.0)
                .continuous_corners()
                .center_y()
                .fill(bg)
                .hover(if active { bg } else { colors.row_hover_bg })
                .hit()
                .on_press(|st: &mut NanoAppManagerState| st.select_nav(AppMgrNav::Settings))
                .child(icon(&MacIcon::GEAR, 14.0).color(ic_fg).a11y_hidden())
                .child(text(label).font(TextStyle::new(12.5, if active { 620.0 } else { 520.0 })).color(fg)),
        )
}
