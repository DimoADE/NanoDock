//! Persistent bottom Start Menu footer (Windows user badge, quick system shortcuts, Launchpad
//! switcher, and upward-opening Liquid Glass power menu) for the Nano Start Menu floating card.

use macos_kit::icons::MacIcon;
use rune::{Anim, Color, El, Icon, TextStyle, col, el, icon, row, spacer, text};

use crate::colors::{
    FloatingElevation, GlassMaterialVariant, apply_floating_elevation_shadow, apply_glass_surface,
    apply_popover_dual_hairline_bezel_with_accessibility, destructive_red, fallback_monogram,
    fallback_tile_gradient,
};
use crate::i18n::UiLocale;
use crate::tokens::{
    APPS_LAUNCHER_HEIGHT_DIP, APPS_LAUNCHER_INNER_RADIUS_DIP, APPS_LAUNCHER_PADDING_DIP,
    APPS_LAUNCHER_WIDTH_DIP, POPOVER_MENU_CORNER_RADIUS_DIP, POPOVER_MENU_PADDING_DIP,
    POPOVER_MENU_ROW_RADIUS_DIP, START_MENU_FOOTER_HEIGHT_DIP,
};

use super::model::StartMenuAction;
use super::sections::LauncherThemeCtx;
use super::state::AppsLauncherState;

static POWER_ICON: Icon = Icon {
    name: "start-menu-power",
    view: 16.0,
    body: r#"<path d="M8 1.8v5.4" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round"/><path d="M4.6 3.7a5.4 5.4 0 1 0 6.8 0" fill="none" stroke="currentColor" stroke-width="1.55" stroke-linecap="round"/>"#,
};

static SIGN_OUT_ICON: Icon = Icon {
    name: "start-menu-sign-out",
    view: 16.0,
    body: r#"<path d="M6.2 2.5H3.8a1.3 1.3 0 0 0-1.3 1.3v8.4a1.3 1.3 0 0 0 1.3 1.3h2.4M10.2 11.2L13.4 8l-3.2-3.2M13 8H6.2" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

struct StartMenuFooterStrings {
    account_label: &'static str,
    files_label: &'static str,
    launchpad_label: &'static str,
    system_settings_label: &'static str,
    nano_settings_label: &'static str,
    power_label: &'static str,
    lock: &'static str,
    sleep: &'static str,
    restart: &'static str,
    shutdown: &'static str,
    sign_out: &'static str,
}

fn footer_strings(locale: UiLocale) -> StartMenuFooterStrings {
    match locale {
        UiLocale::ZhCn => StartMenuFooterStrings {
            account_label: "账户设置",
            files_label: "文件管理器",
            launchpad_label: "启动台",
            system_settings_label: "Windows 设置",
            nano_settings_label: "NanoDock 设置",
            power_label: "电源",
            lock: "锁定",
            sleep: "睡眠",
            restart: "重启",
            shutdown: "关机",
            sign_out: "注销",
        },
        UiLocale::ZhTw => StartMenuFooterStrings {
            account_label: "帳戶設定",
            files_label: "檔案管理器",
            launchpad_label: "啟動台",
            system_settings_label: "Windows 設定",
            nano_settings_label: "NanoDock 設定",
            power_label: "電源",
            lock: "鎖定",
            sleep: "睡眠",
            restart: "重新啟動",
            shutdown: "關機",
            sign_out: "登出",
        },
        UiLocale::ZhHk => StartMenuFooterStrings {
            account_label: "帳戶設定",
            files_label: "檔案管理器",
            launchpad_label: "啟動台",
            system_settings_label: "Windows 設定",
            nano_settings_label: "NanoDock 設定",
            power_label: "電源",
            lock: "鎖定",
            sleep: "睡眠",
            restart: "重新啟動",
            shutdown: "關機",
            sign_out: "登出",
        },
        UiLocale::EnUs => StartMenuFooterStrings {
            account_label: "Account Settings",
            files_label: "NanoFiles",
            launchpad_label: "Launchpad",
            system_settings_label: "Windows Settings",
            nano_settings_label: "NanoDock Settings",
            power_label: "Power",
            lock: "Lock",
            sleep: "Sleep",
            restart: "Restart",
            shutdown: "Shut down",
            sign_out: "Sign out",
        },
    }
}

fn footer_icon_button(
    key: &'static str,
    label: &'static str,
    glyph: &'static Icon,
    action: StartMenuAction,
    ctx: &LauncherThemeCtx,
) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .size(32.0, 32.0)
        .center()
        .radius(APPS_LAUNCHER_INNER_RADIUS_DIP)
        .continuous_corners()
        .fill(Color::TRANSPARENT)
        .hover(ctx.hover_bg)
        .hit()
        .on_press(move |state: &mut AppsLauncherState| {
            state.power_menu_open = false;
            state.dismiss_tile_context_menu();
            if let Some(cb) = &state.callbacks.on_start_menu_action {
                cb(action);
            }
        })
        .child(icon(glyph, 16.0).color(ctx.secondary))
}

fn footer_pill_button(
    key: &'static str,
    label: &'static str,
    glyph: &'static Icon,
    action: StartMenuAction,
    ctx: &LauncherThemeCtx,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .h(32.0)
        .px(10.0)
        .gap(6.0)
        .center_y()
        .radius(APPS_LAUNCHER_INNER_RADIUS_DIP)
        .continuous_corners()
        .fill(ctx.card_well)
        .border(1.0, ctx.card_border)
        .hover(ctx.hover_bg)
        .hit()
        .on_press(move |state: &mut AppsLauncherState| {
            state.power_menu_open = false;
            state.dismiss_tile_context_menu();
            if let Some(cb) = &state.callbacks.on_start_menu_action {
                cb(action);
            }
        })
        .child(icon(glyph, 14.0).color(ctx.secondary))
        .child(
            text(label)
                .font(TextStyle::new(11.5, 560.0))
                .color(ctx.primary),
        )
}

/// Builds the persistent bottom footer bar inside the Nano Start Menu floating card.
pub(super) fn build_start_menu_footer(s: &AppsLauncherState, ctx: &LauncherThemeCtx) -> El {
    let str_set = footer_strings(s.locale);
    let display_name = if s.user_name.trim().is_empty() {
        "User"
    } else {
        s.user_name.trim()
    };
    let (grad_top, grad_bottom) = fallback_tile_gradient(display_name);
    let monogram = fallback_monogram(display_name, "user");

    let avatar = el()
        .key("start-menu-user-avatar")
        .size(26.0, 26.0)
        .center()
        .radius(13.0)
        .gradient(grad_top, grad_bottom)
        .border(1.0, Color::WHITE.alpha(0.28))
        .child(
            text(monogram)
                .font(TextStyle::new(11.5, 700.0))
                .color(Color::WHITE.alpha(0.96)),
        );

    let user_button = row()
        .key("start-menu-user-btn")
        .role("button")
        .label(format!("{display_name} - {}", str_set.account_label))
        .h(34.0)
        .pl(5.0)
        .pr(10.0)
        .gap(8.0)
        .center_y()
        .radius(APPS_LAUNCHER_INNER_RADIUS_DIP)
        .continuous_corners()
        .fill(Color::TRANSPARENT)
        .hover(ctx.hover_bg)
        .hit()
        .on_press(|state: &mut AppsLauncherState| {
            state.power_menu_open = false;
            state.dismiss_tile_context_menu();
            if let Some(cb) = &state.callbacks.on_start_menu_action {
                cb(StartMenuAction::OpenAccountSettings);
            }
        })
        .child(avatar)
        .child(
            text(display_name)
                .truncate()
                .max_w(168.0)
                .font(TextStyle::new(12.5, 560.0))
                .color(ctx.primary),
        );

    let power_btn = el()
        .key("start-menu-power-btn")
        .role("button")
        .label(str_set.power_label)
        .size(32.0, 32.0)
        .center()
        .radius(APPS_LAUNCHER_INNER_RADIUS_DIP)
        .continuous_corners()
        .fill(if s.power_menu_open {
            ctx.hover_bg
        } else {
            Color::TRANSPARENT
        })
        .border(
            1.0,
            if s.power_menu_open {
                ctx.card_border
            } else {
                Color::TRANSPARENT
            },
        )
        .hover(ctx.hover_bg)
        .hit()
        .on_press(|state: &mut AppsLauncherState| {
            let next = !state.power_menu_open;
            state.dismiss_tile_context_menu();
            state.power_menu_open = next;
        })
        .child(icon(&POWER_ICON, 15.5).color(ctx.primary));

    let quick_actions = row()
        .key("start-menu-footer-actions")
        .gap(4.0)
        .center_y()
        .hover_motion_within(Anim::INSTANT, Anim::INSTANT)
        .child(footer_pill_button(
            "start-menu-launchpad-btn",
            str_set.launchpad_label,
            &MacIcon::APP_GRID,
            StartMenuAction::OpenLaunchpad,
            ctx,
        ))
        .child(el().w(4.0).h(1.0))
        .child(footer_icon_button(
            "start-menu-files-btn",
            str_set.files_label,
            &MacIcon::FOLDER,
            StartMenuAction::OpenFiles,
            ctx,
        ))
        .child(footer_icon_button(
            "start-menu-win-settings-btn",
            str_set.system_settings_label,
            &MacIcon::GEAR,
            StartMenuAction::OpenSystemSettings,
            ctx,
        ))
        .child(footer_icon_button(
            "start-menu-nano-settings-btn",
            str_set.nano_settings_label,
            &MacIcon::SLIDERS_HORIZONTAL,
            StartMenuAction::OpenNanoSettings,
            ctx,
        ))
        .child(el().w(1.0).h(16.0).mx(4.0).fill(ctx.sep))
        .child(power_btn);

    col()
        .key("start-menu-footer")
        .w_full()
        .h(START_MENU_FOOTER_HEIGHT_DIP)
        .gap(6.0)
        .child(el().w_full().h(1.0).fill(ctx.sep))
        .child(
            row()
                .w_full()
                .h(37.0)
                .px(2.0)
                .center_y()
                .child(user_button)
                .child(spacer())
                .child(quick_actions),
        )
}

fn power_menu_row(
    key: &'static str,
    label: &'static str,
    glyph: &'static Icon,
    action: StartMenuAction,
    destructive: bool,
    ctx: &LauncherThemeCtx,
) -> El {
    let fg = if destructive {
        destructive_red()
    } else {
        ctx.primary
    };
    let icon_color = if destructive {
        destructive_red()
    } else {
        ctx.secondary
    };
    row()
        .key(key)
        .role("menuitem")
        .label(label)
        .w_full()
        .h(30.0)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .radius(POPOVER_MENU_ROW_RADIUS_DIP)
        .continuous_corners()
        .hover(ctx.hover_bg)
        .hit()
        .on_press(move |state: &mut AppsLauncherState| {
            state.power_menu_open = false;
            if let Some(cb) = &state.callbacks.on_start_menu_action {
                cb(action);
            }
        })
        .child(icon(glyph, 14.0).color(icon_color))
        .child(
            text(label)
                .font(TextStyle::new(12.5, if destructive { 580.0 } else { 520.0 }))
                .color(fg),
        )
}

/// Builds the upward-opening Liquid Glass power menu anchored above the footer power button.
pub(super) fn build_power_dropdown_menu(
    s: &AppsLauncherState,
    ctx: &LauncherThemeCtx,
) -> El {
    let str_set = footer_strings(s.locale);
    let menu_w = 168.0_f32;
    let menu_h = 172.0_f32;
    let menu_x = (APPS_LAUNCHER_WIDTH_DIP - APPS_LAUNCHER_PADDING_DIP - menu_w - 2.0).max(8.0);
    let menu_y = (APPS_LAUNCHER_HEIGHT_DIP
        - APPS_LAUNCHER_PADDING_DIP
        - START_MENU_FOOTER_HEIGHT_DIP
        - menu_h
        - 4.0)
        .max(8.0);

    let menu_rows = col()
        .key("start-menu-power-menu")
        .w(menu_w)
        .padding(POPOVER_MENU_PADDING_DIP)
        .gap(2.0)
        .radius(POPOVER_MENU_CORNER_RADIUS_DIP)
        .continuous_corners()
        .hover_motion_within(Anim::INSTANT, Anim::INSTANT)
        .child(power_menu_row(
            "start-menu-power-lock",
            str_set.lock,
            &MacIcon::LOCK,
            StartMenuAction::Lock,
            false,
            ctx,
        ))
        .child(power_menu_row(
            "start-menu-power-sleep",
            str_set.sleep,
            &MacIcon::MOON,
            StartMenuAction::Sleep,
            false,
            ctx,
        ))
        .child(power_menu_row(
            "start-menu-power-restart",
            str_set.restart,
            &MacIcon::REFRESH,
            StartMenuAction::Restart,
            false,
            ctx,
        ))
        .child(power_menu_row(
            "start-menu-power-shutdown",
            str_set.shutdown,
            &POWER_ICON,
            StartMenuAction::Shutdown,
            true,
            ctx,
        ))
        .child(el().w_full().h(1.0).my(2.0).fill(ctx.sep))
        .child(power_menu_row(
            "start-menu-power-signout",
            str_set.sign_out,
            &SIGN_OUT_ICON,
            StartMenuAction::SignOut,
            false,
            ctx,
        ));

    let surfaced = apply_popover_dual_hairline_bezel_with_accessibility(
        apply_floating_elevation_shadow(
            apply_glass_surface(
                menu_rows,
                GlassMaterialVariant::Regular,
                ctx.dark,
                ctx.reduce_transparency,
            ),
            FloatingElevation::Popover,
            ctx.dark,
        ),
        ctx.scale,
        ctx.dark,
        ctx.reduce_transparency,
    );

    el().key("start-menu-power-backdrop")
        .absolute(0.0, 0.0)
        .size(APPS_LAUNCHER_WIDTH_DIP, APPS_LAUNCHER_HEIGHT_DIP)
        .hit()
        .on_press(|state: &mut AppsLauncherState| {
            state.power_menu_open = false;
        })
        .child(el().absolute(menu_x, menu_y).child(surfaced))
}
