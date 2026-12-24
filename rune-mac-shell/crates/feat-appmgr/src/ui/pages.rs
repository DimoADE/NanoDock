//! Full-width Startup & Privacy management pages plus shared page shell helpers.

use macos_kit::MacTheme;
use macos_kit::controls::{MacButton, MacSwitch};
use macos_kit::tokens::ControlSize;
use rune::{El, ScrollSpec, TextStyle, col, el, row, text};
use shell_ui::colors::{FilesColors, MonitorPalette};

use super::i18n::{AppMgrStrings, app_mgr_strings};
use super::model::{
    AppDetailTab, AppEntry, AppFilter, AppMgrAction, AppMgrNav, PermissionKind, PrivacyPageFilter,
    StartupEntry, StartupSource,
};
use super::state::NanoAppManagerState;
use super::widgets::{
    PillTone, app_brand_badge, group_card, group_row, page_filter_chip, status_pill,
};

/// Builds the full-width Startup management page (`nav == AppMgrNav::Startup`).
pub fn build_startup_page(
    state: &NanoAppManagerState,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> El {
    let s = app_mgr_strings(state.locale);
    let ratio = format!(
        "{} {} / {}",
        s.startup_enabled_ratio_prefix,
        state.enabled_startup_count(),
        state.total_startup_count()
    );
    let header = page_header(
        "appmgr-startup-head",
        s.startup_page_title,
        s.startup_page_sub,
        Some(status_pill(&ratio, None, PillTone::Neutral, theme, mon)),
        theme,
        colors,
    );

    let mut chips = row().key("appmgr-startup-filters").gap(6.0).center_y().child(
        page_filter_chip(
            "appmgr-st-filter-all",
            s.source_all,
            state.startup_source_filter.is_none(),
            |st| st.startup_source_filter = None,
            theme,
            mon,
        ),
    );
    for src in StartupSource::ALL {
        chips = chips.child(page_filter_chip(
            format!("appmgr-st-filter-{src:?}"),
            s.startup_source_label(src),
            state.startup_source_filter == Some(src),
            move |st| st.startup_source_filter = Some(src),
            theme,
            mon,
        ));
    }

    let mut rows = Vec::new();
    for app in &state.apps {
        for item in &app.startup_items {
            if state.startup_source_filter.is_some_and(|src| item.source != src) {
                continue;
            }
            rows.push(build_global_startup_row(app, item, s, theme, mon));
        }
    }

    let body = col()
        .key("appmgr-startup-body")
        .w_full()
        .px(18.0)
        .py(16.0)
        .gap(14.0)
        .child(chips)
        .child(group_card("appmgr-startup-list", rows, theme, colors, mon));

    page_shell("appmgr-startup-page", header, body, colors)
}

fn build_global_startup_row(
    app: &AppEntry,
    item: &StartupEntry,
    s: &AppMgrStrings,
    theme: &MacTheme,
    mon: &MonitorPalette,
) -> El {
    let p = theme.palette();
    let tone = if item.stealth { PillTone::Warn } else { PillTone::Neutral };
    let left = row()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(10.0)
        .center_y()
        .child(app_brand_badge(app, false, theme))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    row()
                        .gap(6.0)
                        .center_y()
                        .child(
                            text(&item.name)
                                .font(TextStyle::new(12.5, 580.0))
                                .color(p.label_primary)
                                .truncate()
                                .shrink(),
                        )
                        .child(status_pill(
                            s.startup_source_label(item.source),
                            None,
                            tone,
                            theme,
                            mon,
                        )),
                )
                .child(
                    text(format!(
                        "{} · {}{}",
                        app.name,
                        s.impact_prefix,
                        s.impact_label(item.impact)
                    ))
                    .font(TextStyle::new(11.0, 450.0))
                    .color(p.label_secondary)
                    .truncate(),
                ),
        );

    let item_id = item.id.clone();
    group_row(
        format!("appmgr-global-st-{}", item.id),
        left,
        MacSwitch::new(item.enabled)
            .key(format!("appmgr-global-st-sw-{}", item.id))
            .label(&item.name)
            .hide_label()
            .size(ControlSize::Small)
            .on_toggle(move |st: &mut NanoAppManagerState| st.toggle_startup_item(&item_id))
            .build(theme),
    )
}

/// Builds the full-width Privacy & Network Control page (`nav == AppMgrNav::Privacy`).
pub fn build_privacy_page(
    state: &NanoAppManagerState,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> El {
    let s = app_mgr_strings(state.locale);
    let header = page_header(
        "appmgr-privacy-head",
        s.privacy_page_title,
        s.privacy_page_sub,
        None,
        theme,
        colors,
    );

    let mut chips = row().key("appmgr-privacy-filters").gap(6.0).center_y();
    for f in PrivacyPageFilter::ALL {
        chips = chips.child(page_filter_chip(
            format!("appmgr-priv-filter-{f:?}"),
            s.privacy_filter_label(f),
            state.privacy_filter == f,
            move |st| st.privacy_filter = f,
            theme,
            mon,
        ));
    }

    let rows = collect_privacy_rows(state, s, theme, mon);
    let list_el = if rows.is_empty() {
        group_card(
            "appmgr-privacy-empty-card",
            vec![
                row().w_full().px(14.0).py(20.0).center().child(
                    text(s.privacy_empty)
                        .font(TextStyle::new(12.0, 480.0))
                        .color(theme.palette().label_secondary),
                ),
            ],
            theme,
            colors,
            mon,
        )
    } else {
        group_card("appmgr-privacy-list", rows, theme, colors, mon)
    };

    let body = col()
        .key("appmgr-privacy-body")
        .w_full()
        .px(18.0)
        .py(16.0)
        .gap(14.0)
        .child(chips)
        .child(list_el);

    page_shell("appmgr-privacy-page", header, body, colors)
}

fn collect_privacy_rows(
    state: &NanoAppManagerState,
    s: &AppMgrStrings,
    theme: &MacTheme,
    mon: &MonitorPalette,
) -> Vec<El> {
    let mut rows = Vec::new();
    for app in &state.apps {
        let include_fw = matches!(
            state.privacy_filter,
            PrivacyPageFilter::All | PrivacyPageFilter::FirewallBlocked
        );
        if include_fw && app.firewall_blocked {
            rows.push(build_privacy_entry_row(
                app,
                "fw",
                s.firewall_rule_title,
                s.firewall_rule_sub,
                s.pill_blocked,
                PillTone::Danger,
                true,
                s,
                theme,
                mon,
            ));
        }
        if state.privacy_filter == PrivacyPageFilter::FirewallBlocked {
            continue;
        }
        for (idx, perm) in app.permissions.iter().enumerate() {
            let keep = match state.privacy_filter {
                PrivacyPageFilter::All => true,
                PrivacyPageFilter::Live => perm.live,
                PrivacyPageFilter::Camera => perm.kind == PermissionKind::Camera,
                PrivacyPageFilter::Microphone => perm.kind == PermissionKind::Microphone,
                PrivacyPageFilter::FirewallBlocked => false,
            };
            if !keep {
                continue;
            }
            let badge = if perm.live { s.pill_in_use } else { perm.status_label.as_str() };
            let tone = if perm.live { PillTone::Danger } else { PillTone::Ok };
            let sub = format!("{}{}", s.last_used_prefix, perm.last_used);
            rows.push(build_privacy_entry_row(
                app,
                &format!("p{idx}"),
                &perm.label,
                &sub,
                badge,
                tone,
                false,
                s,
                theme,
                mon,
            ));
        }
    }
    rows
}

#[allow(clippy::too_many_arguments)]
fn build_privacy_entry_row(
    app: &AppEntry,
    tag: &str,
    title: &str,
    sub: &str,
    badge: &str,
    tone: PillTone,
    is_fw: bool,
    s: &AppMgrStrings,
    theme: &MacTheme,
    mon: &MonitorPalette,
) -> El {
    let p = theme.palette();
    let app_id = app.id.clone();
    let action = if is_fw {
        MacButton::new(s.restore_network)
            .key(format!("appmgr-priv-unblock-{}", app.id))
            .size(ControlSize::Small)
            .on_press(move |st: &mut NanoAppManagerState| st.toggle_firewall(&app_id))
            .build(theme)
    } else {
        MacButton::new(s.manage_btn)
            .key(format!("appmgr-priv-jump-{}-{tag}", app.id))
            .size(ControlSize::Small)
            .on_press(move |st: &mut NanoAppManagerState| {
                st.nav = AppMgrNav::Apps;
                st.app_filter = AppFilter::All;
                st.selected_app_id = app_id.clone();
                st.detail_tab = AppDetailTab::Permissions;
                st.emit(AppMgrAction::SelectApp(app_id.clone()));
                st.emit(AppMgrAction::SelectDetailTab(AppDetailTab::Permissions));
            })
            .build(theme)
    };

    let left = row()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(10.0)
        .center_y()
        .child(app_brand_badge(app, false, theme))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    row()
                        .gap(6.0)
                        .center_y()
                        .child(
                            text(&app.name)
                                .font(TextStyle::new(12.5, 580.0))
                                .color(p.label_primary)
                                .truncate()
                                .shrink(),
                        )
                        .child(status_pill(badge, None, tone, theme, mon)),
                )
                .child(
                    text(format!("{title} · {sub}"))
                        .font(TextStyle::new(11.0, 450.0))
                        .color(p.label_secondary)
                        .truncate(),
                ),
        );

    group_row(format!("appmgr-priv-row-{}-{tag}", app.id), left, action)
}

/// Shared top header banner for full-width management pages.
pub fn page_header(
    key: &'static str,
    title: &'static str,
    subtitle: &'static str,
    trailing: Option<El>,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let p = theme.palette();
    let mut r = row()
        .w_full()
        .px(18.0)
        .py(13.0)
        .gap(12.0)
        .center_y()
        .fill(colors.command_bar_bg)
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(3.0)
                .child(text(title).font(TextStyle::new(15.5, 680.0)).color(p.label_primary))
                .child(
                    text(subtitle)
                        .font(TextStyle::new(11.5, 450.0))
                        .color(p.label_secondary)
                        .truncate(),
                ),
        );
    if let Some(end) = trailing {
        r = r.child(end);
    }
    col()
        .key(key)
        .w_full()
        .child(r)
        .child(el().w_full().h(theme.hairline_dip()).fill(colors.hairline).a11y_hidden())
}

/// Shared scrollable vertical shell for full-width management pages.
pub fn page_shell(key: &'static str, header: El, body: El, colors: &FilesColors) -> El {
    col()
        .key(key)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .min_h(0.0)
        .fill(colors.content_bg)
        .child(header)
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body),
        )
}
