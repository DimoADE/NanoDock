use rune::{
    Anim, Color, Cx, El, Key, KeyEvent, Spring, TextStyle, Tx, col, el, icon, row, spacer, text,
};

use crate::colors::{
    FloatingElevation, GlassMaterialVariant, apply_floating_elevation_shadow,
    apply_popover_dual_hairline_bezel_with_accessibility, cc_slider_trough,
    destructive_red, fg_muted, fg_primary, fg_secondary, popover_hover_fill,
    popover_separator, srgb_rgba,
};
use crate::i18n::UiLocale;
use crate::motion::{
    SPRING_CC_FLOATING_SHEET, SPRING_PANEL_POP, ShellMotionProfile, TRANSITION_MENU_HOVER_SWITCH,
    TRANSITION_MENU_OPEN, popover_content_open_anim,
};
use crate::tokens::{
    POPOVER_SOFT_CLIP_BOTTOM_DIP, POPOVER_SOFT_CLIP_EDGE_DIP, VOLUME_HUD_ICON_BOX_RADIUS_DIP,
    VOLUME_HUD_ICON_SIZE_DIP, VOLUME_HUD_PAD_X_DIP, VOLUME_HUD_PAD_Y_DIP,
    VOLUME_HUD_TRACK_HEIGHT_DIP, VOLUME_HUD_TRACK_RADIUS_DIP, VOLUME_HUD_WIDTH_DIP,
};

use super::battery::battery_popover_body;
use super::control_center::{control_center_body, network_menu_body};
use super::icons::{
    PC_MONITOR_ICON, SPEAKER_ICON, SPEAKER_MUTED_ICON,
};
use super::ime::ime_popover_body;
use super::menu::{menu_body, submenu_body};
use super::model::{
    AboutPcState, PopoverContent, PopoverMenuItem, PopoverState, popover_corner_radius_dip,
};
use super::notification::notification_center_body;
use super::safely_remove::safely_remove_body;
use super::folder_stack::downloads_stack_body;
use super::stack_editor::stack_editor_body;
use super::tray_overflow::tray_overflow_body;
use super::widget_gallery::widget_gallery_body;
use super::widget_inspector::widget_inspector_body;
use super::widget_settings::widget_settings_body;
use super::window_fan::window_fan_body;

/// Frame poll hook for `PopoverState` driving menu click confirmation flashes,
/// Control Center iOS floating sheet morph springs (`SPRING_CC_FLOATING_SHEET`), and
/// copied-IP toast expiry while emitting zero idle wakeups otherwise.
pub fn popover_poll(s: &mut PopoverState, now: f64, tx: &mut rune::Tx) -> bool {
    let prev_now = s.clock_now;
    let dt = if prev_now > 0.0 && now > prev_now {
        (now - prev_now).clamp(1.0 / 360.0, 0.05) as f32
    } else {
        1.0 / 120.0
    };

    let prev_phase = s.confirm_flash.as_ref().map(|f| f.phase);
    let flash_active = s.advance_confirm_flash(now);
    let next_phase = s.confirm_flash.as_ref().map(|f| f.phase);
    let mut needs_rebuild = prev_phase != next_phase;

    // Advance Control Center iOS floating sheet morph spring (`0.22s, zeta = 0.94`, or
    // `<= 80ms` critically damped opacity fade under Reduce Motion) at native display VSync.
    // Intermediate frames push Live offset/scale/opacity handles with zero tree rebuild; only
    // structural boundary crossings (`progress >= 0.45` bento visibility or settling) rebuild.
    let mut sheet_active = false;
    if !s.sheet_anim.settled {
        let prev_progress = s.sheet_anim.pos.clamp(0.0, 1.0);
        let prev_bento_hidden = prev_progress >= 0.45;
        let elapsed = if s.sheet_last_step_now > 0.0 && now > s.sheet_last_step_now {
            now - s.sheet_last_step_now
        } else {
            f64::from(dt)
        };
        let motion_profile = ShellMotionProfile::from_config(&s.motion_config, s.reduce_motion);
        let sheet_spring = if motion_profile.reduce_motion {
            motion_profile.opacity_spring(SPRING_CC_FLOATING_SHEET)
        } else {
            SPRING_CC_FLOATING_SHEET
        };
        if sheet_spring == Spring::NONE {
            s.sheet_anim.snap_to(s.sheet_anim.target);
        } else {
            s.sheet_anim
                .step(sheet_spring, elapsed.clamp(1.0 / 360.0, 0.05) as f32);
        }
        s.sheet_last_step_now = now;
        s.sync_sheet_live_handles();
        let next_progress = s.sheet_anim.pos.clamp(0.0, 1.0);
        let next_bento_hidden = next_progress >= 0.45;
        if s.sheet_anim.settled || prev_bento_hidden != next_bento_hidden {
            tx.instant();
            needs_rebuild = true;
        }
        if s.sheet_anim.settled && s.sheet_anim.target <= 0.0 {
            s.sheet_render_kind = None;
            s.sheet_last_step_now = 0.0;
        } else if !s.sheet_anim.settled {
            sheet_active = true;
        }
    }

    // Expire transient `"Copied"` feedback badge in Wired floating sheet (zero spinning wakeups).
    if let Some(cc_rt) = s.cc_runtime_mut()
        && let Some((_, expiry)) = cc_rt.copied_ip_flash
    {
        if now >= expiry {
            cc_rt.copied_ip_flash = None;
            needs_rebuild = true;
        } else {
            tx.wake_at(expiry);
        }
    }

    let (fan_rebuilt, fan_active) = s.step_window_fan_springs(now, dt);
    let (se_rebuilt, se_active) = s.step_stack_editor_spring(dt);
    needs_rebuild |= fan_rebuilt || se_rebuilt;

    if flash_active || sheet_active || fan_active || se_active {
        tx.wake_after(std::time::Duration::ZERO);
        if !needs_rebuild {
            tx.live_only();
        }
    }
    needs_rebuild
}

#[allow(clippy::too_many_arguments)]
fn build_popover_card_chrome(
    s: &PopoverState,
    key: String,
    body: El,
    needs_card_clip: bool,
    fixed_size_dip: Option<(f32, f32)>,
    radius: f32,
    glass_variant: GlassMaterialVariant,
    elevation: FloatingElevation,
    dark: bool,
    scale: f32,
    scale_spring: Spring,
    opacity_spring: Spring,
    content_open_anim: Anim,
) -> El {
    let mut clip_body = col()
        .key(format!("{key}-clip"))
        .w_full()
        .h_full()
        .radius(radius)
        .continuous_corners();
    if needs_card_clip {
        clip_body = clip_body.clip_rounded(radius);
    }
    let clip_body = clip_body.child(body);
    let clip_body = if s.confirm_flash.is_some() {
        clip_body.live_opacity(&s.content_opacity)
    } else {
        clip_body.live_opacity(s.content_opacity.smooth_with(content_open_anim))
    };

    let material = crate::surface_material::SurfaceMaterial::popover(
        glass_variant,
        s.surface_style(),
        dark,
        s.reduce_transparency,
    )
    .with_dpi_scale(scale);
    let is_liquid_glass = material.is_liquid_glass();
    let card_shell = material.apply(col().key(key).radius(radius).continuous_corners());
    let card_shell = if let Some((cw, ch)) = fixed_size_dip {
        apply_floating_elevation_shadow(card_shell.size(cw, ch), elevation, dark)
    } else {
        card_shell.w_full().h_full()
    };

    let mut card = if is_liquid_glass {
        card_shell
    } else {
        apply_popover_dual_hairline_bezel_with_accessibility(
            card_shell,
            scale,
            dark,
            s.reduce_transparency,
        )
    }
    .origin(0.5, 0.0)
    .live_scale(s.enter_scale.smooth(scale_spring))
    .on_mount(|state: &mut PopoverState, _tx: &mut Tx| {
        if state.is_open && state.confirm_flash.is_none() {
            state.enter_scale.set(1.0);
            state.enter_opacity.set(1.0);
            state.content_opacity.set(1.0);
        }
    })
    .child(clip_body);

    if s.confirm_flash.is_some() {
        card = card.live_opacity(&s.enter_opacity);
    } else {
        card = card.live_opacity(s.enter_opacity.smooth(opacity_spring));
    }
    card
}

struct PopoverChromeConfig {
    radius: f32,
    glass_variant: GlassMaterialVariant,
    elevation: FloatingElevation,
    dark: bool,
    scale: f32,
    scale_spring: Spring,
    opacity_spring: Spring,
    content_open_anim: Anim,
}

fn wrap_popover_root_with_shadow_margin(root: El, content: El, margin: f32) -> El {
    if margin > 0.0 {
        let outer_pad = 1.0_f32.min(margin);
        let inner_pad = (margin - outer_pad).max(0.0);
        let shadow_clip = el()
            .key("popover-shadow-clip")
            .w_full()
            .h_full()
            .clip_fade(
                POPOVER_SOFT_CLIP_EDGE_DIP,
                POPOVER_SOFT_CLIP_EDGE_DIP,
                POPOVER_SOFT_CLIP_EDGE_DIP,
                POPOVER_SOFT_CLIP_BOTTOM_DIP,
            )
            .padding(inner_pad)
            .child(content);
        root.padding(outer_pad).child(shadow_clip)
    } else {
        root.child(content)
    }
}

#[allow(clippy::too_many_arguments)]
fn build_cascading_menu_popover(
    s: &PopoverState,
    title: Option<&str>,
    items: &[PopoverMenuItem],
    active_submenu: Option<([f32; 4], usize, &[PopoverMenuItem])>,
    layout: super::model::MenuSubmenuLayoutDip,
    margin: f32,
    flash: Option<(&str, super::model::MenuConfirmFlashPhase)>,
    cfg: &PopoverChromeConfig,
) -> El {
    let pr = layout.parent_rect;
    let parent_body = menu_body(
        title,
        items,
        cfg.dark,
        flash,
        s.option_alt_held,
        s.hovered_menu_index,
        s.open_submenu_index,
        s.reduce_transparency,
    );
    let mut parent_card = build_popover_card_chrome(
        s,
        format!("popover-card-{}", s.open_generation),
        parent_body,
        true,
        if margin > 0.0 {
            Some((pr[2], pr[3]))
        } else {
            None
        },
        cfg.radius,
        cfg.glass_variant,
        cfg.elevation,
        cfg.dark,
        cfg.scale,
        cfg.scale_spring,
        cfg.opacity_spring,
        cfg.content_open_anim,
    )
    .absolute(pr[0], pr[1]);
    if margin <= 0.0 {
        parent_card = parent_card.size(pr[2], pr[3]);
    }

    let (tw, th) = layout.total_size;
    let mut group = el()
        .key(format!("popover-menu-group-{}", s.open_generation))
        .size(tw, th)
        .child(parent_card);

    if let Some((sr, open_idx, sub_items)) = active_submenu {
        let sub_body = submenu_body(
            sub_items,
            cfg.dark,
            flash,
            s.option_alt_held,
            s.hovered_submenu_item_index,
        );
        let mut sub_card = build_popover_card_chrome(
            s,
            format!("popover-submenu-card-{}-{}", s.open_generation, open_idx),
            sub_body,
            true,
            if margin > 0.0 {
                Some((sr[2], sr[3]))
            } else {
                None
            },
            cfg.radius,
            cfg.glass_variant,
            cfg.elevation,
            cfg.dark,
            cfg.scale,
            cfg.scale_spring,
            cfg.opacity_spring,
            cfg.content_open_anim,
        )
        .absolute(sr[0], sr[1]);
        if margin <= 0.0 {
            sub_card = sub_card.size(sr[2], sr[3]);
        }
        group = group.child(sub_card);
        if let Some(br) = layout.bridge_rect {
            group = group.child(
                el().key("popover-submenu-bridge")
                    .absolute(br[0], br[1])
                    .size(br[2], br[3])
                    .hit()
                    .on_hover_change(|_: &mut PopoverState, _, _| {}),
            );
        }
    }
    group
}

fn build_floating_panel_stage(s: &PopoverState, body: El, cfg: &PopoverChromeConfig) -> El {
    let (width, height) = s.card_size_dip();
    let stage = el()
        .key(format!("floating-panel-{}", s.open_generation))
        .size(width, height);
    super::floating_panels::panel_background(stage, s, cfg.radius)
        .live_opacity(s.enter_opacity.smooth(cfg.opacity_spring))
        .on_mount(|state: &mut PopoverState, _: &mut Tx| {
            if state.is_open {
                state.enter_scale.set(1.0);
                state.enter_opacity.set(1.0);
                state.content_opacity.set(1.0);
            }
        })
        .child(body)
}

fn build_popover_body(
    s: &PopoverState,
    dark: bool,
    scale: f32,
    motion_profile: ShellMotionProfile,
    flash: Option<(&str, super::model::MenuConfirmFlashPhase)>,
) -> El {
    match &s.content {
        PopoverContent::Menu { title, items } => menu_body(
            title.as_deref(),
            items,
            dark,
            flash,
            s.option_alt_held,
            s.hovered_menu_index,
            s.open_submenu_index,
            s.reduce_transparency,
        ),
        PopoverContent::ControlCenter(cc) => {
            control_center_body(s, cc, dark, scale, s.reduce_transparency, motion_profile)
        }
        PopoverContent::NetworkMenu(net) => {
            network_menu_body(s, net, dark, scale, motion_profile)
        }
        PopoverContent::NotificationCenter(nc) => {
            let empty_icons = std::collections::HashMap::new();
            let icons = s.notification_runtime().map_or(&empty_icons, |rt| &rt.icons);
            let on_widget_node_action = s.callbacks.on_action.as_ref().map(|cb| {
                let cb = std::sync::Arc::clone(cb);
                std::sync::Arc::new(move |token| {
                    cb(super::model::PopoverAction::WidgetNodeAction(token));
                }) as crate::widget_renderer::WidgetNodeActionCallback
            });
            notification_center_body(
                s,
                nc,
                icons,
                dark,
                s.surface_style(),
                s.reduce_transparency,
                motion_profile,
                on_widget_node_action,
            )
        }
        PopoverContent::Battery(bat) => {
            battery_popover_body(bat, dark, scale, s.surface_style(), s.reduce_transparency)
        }
        PopoverContent::Ime(ime) => {
            ime_popover_body(ime, dark, scale, s.surface_style(), s.reduce_transparency)
        }
        PopoverContent::SafelyRemove(sr) => safely_remove_body(sr, dark, s.reduce_transparency),
        PopoverContent::AboutPc(about) => about_pc_body(about, dark),
        PopoverContent::Tooltip(label) => tooltip_body(label, dark),
        PopoverContent::TrayOverflow {
            items,
            color_icons,
            locale,
        } => tray_overflow_body(s, items, *color_icons, *locale, dark, motion_profile),
        PopoverContent::VolumeHud {
            level,
            muted,
            locale,
        } => build_volume_hud_tree(*level, *muted, *locale, dark),
        PopoverContent::DownloadsStack {
            presentation,
            folder_title,
            folder_path,
            items,
            error_or_empty_hint,
            locale,
        } => {
            let empty_icons = std::collections::HashMap::new();
            let icons = s.downloads_stack_runtime().map_or(&empty_icons, |rt| &rt.icons);
            downloads_stack_body(
                *presentation,
                folder_title,
                folder_path,
                items,
                icons,
                error_or_empty_hint.as_deref(),
                *locale,
                dark,
            )
        }
        PopoverContent::WindowFan {
            app_id,
            app_name,
            windows,
            locale,
        } => window_fan_body(s, app_id, app_name, windows, *locale, dark),
        PopoverContent::WidgetGallery(gal) => {
            widget_gallery_body(s, gal, dark, s.reduce_transparency)
        }
        PopoverContent::StackEditor(ed) => stack_editor_body(s, ed, dark, s.reduce_transparency),
        PopoverContent::WidgetInspector(insp) => {
            widget_inspector_body(insp, dark, s.reduce_transparency)
        }
        PopoverContent::WidgetSettings(ws) => {
            widget_settings_body(s, ws, dark, s.reduce_transparency)
        }
        PopoverContent::WidgetInlineEditor(ed) => {
            super::widget_inline_editor::widget_inline_editor_body(s, ed, dark, s.reduce_transparency)
        }
    }
}

/// Declarative Rune view for the shared frosted-glass `PopoverWindow`.
///
/// Uses standard circular corners (`n = 2`) matching DirectComposition's `update_circular_rounded_region`
/// plus a DPI-aware Dual-Hairline Bezel and an outer transparent shadow margin when `shadow_margin_dip > 0.0`.
pub fn popover_view(s: &PopoverState, cx: &mut Cx<PopoverState>) -> El {
    cx.zoom(crate::tokens::shell_scale() as f32);
    let dark = super::floating_panels::effective_panel_dark(&s.content, s.dark);
    let scale = cx.env().scale.max(0.5);
    let radius = popover_corner_radius_dip(&s.content);
    let flash = s.active_confirm_flash();
    let motion_profile = ShellMotionProfile::from_config(&s.motion_config, s.reduce_motion);

    let is_panel = matches!(
        s.content,
        PopoverContent::ControlCenter(_)
            | PopoverContent::NetworkMenu(_)
            | PopoverContent::NotificationCenter(_)
            | PopoverContent::Battery(_)
            | PopoverContent::Ime(_)
            | PopoverContent::SafelyRemove(_)
            | PopoverContent::AboutPc(_)
            | PopoverContent::WidgetGallery(_)
            | PopoverContent::StackEditor(_)
            | PopoverContent::WidgetInspector(_)
            | PopoverContent::WidgetSettings(_)
            | PopoverContent::WidgetInlineEditor(_)
    );
    let enter_spring = if s.hover_switch_instant {
        TRANSITION_MENU_HOVER_SWITCH
    } else if is_panel {
        SPRING_PANEL_POP
    } else {
        TRANSITION_MENU_OPEN
    };
    let cfg = PopoverChromeConfig {
        radius,
        glass_variant: if matches!(s.content, PopoverContent::VolumeHud { .. }) {
            GlassMaterialVariant::Clear
        } else {
            GlassMaterialVariant::Regular
        },
        elevation: if is_panel {
            FloatingElevation::Panel
        } else {
            FloatingElevation::Popover
        },
        dark,
        scale,
        scale_spring: motion_profile.spring_or_instant(enter_spring),
        opacity_spring: motion_profile.opacity_spring(enter_spring),
        content_open_anim: popover_content_open_anim(
            is_panel,
            s.hover_switch_instant,
            s.reduce_motion,
        ),
    };
    let needs_card_clip = !matches!(
        s.content,
        PopoverContent::ControlCenter(_)
            | PopoverContent::NetworkMenu(_)
            | PopoverContent::Battery(_)
            | PopoverContent::Ime(_)
    );
    let margin = s.shadow_margin_dip.max(0.0);

    let root = el()
        .key("popover-root")
        .w_full()
        .h_full()
        .focusable(true)
        .no_focus_ring()
        .on_key_preview(|state: &mut PopoverState, ev: &KeyEvent, tx: &mut Tx| {
            if ev.key == Key::Escape {
                if state.handle_escape_key(Some(tx)) {
                    return true;
                }
                state
                    .callbacks
                    .emit_action(super::model::PopoverAction::Dismiss);
                return true;
            }
            false
        });

    if let PopoverContent::Menu { title, items } = &s.content
        && let Some(layout) = s.active_menu_layout_dip()
        && layout.has_reserved_submenu_space()
    {
        let active_submenu = layout
            .submenu_rect
            .zip(s.open_submenu_index)
            .and_then(|(sr, open_idx)| match items.get(open_idx) {
                Some(PopoverMenuItem::Submenu {
                    items: sub_items, ..
                }) => Some((sr, open_idx, sub_items.as_slice())),
                _ => None,
            });
        let group = build_cascading_menu_popover(
            s,
            title.as_deref(),
            items,
            active_submenu,
            layout,
            margin,
            flash,
            &cfg,
        );
        return wrap_popover_root_with_shadow_margin(root, group, margin);
    }

    let body = build_popover_body(s, dark, scale, motion_profile, flash);
    if matches!(s.content, PopoverContent::WindowFan { .. }) {
        return wrap_popover_root_with_shadow_margin(root, body, margin);
    }
    if super::floating_panels::has_center_mist(&s.content) {
        let stage = build_floating_panel_stage(s, body, &cfg);
        return wrap_popover_root_with_shadow_margin(root, stage, margin);
    }

    let card = build_popover_card_chrome(
        s,
        format!("popover-card-{}", s.open_generation),
        body,
        needs_card_clip,
        (margin > 0.0).then(|| s.card_size_dip()),
        cfg.radius,
        cfg.glass_variant,
        cfg.elevation,
        cfg.dark,
        cfg.scale,
        cfg.scale_spring,
        cfg.opacity_spring,
        cfg.content_open_anim,
    );
    let card = if s.drag_out_dimmed() {
        card.opacity(0.16)
    } else {
        card
    };

    let mut wrapped = wrap_popover_root_with_shadow_margin(root, card, margin);
    if let PopoverContent::WidgetGallery(gal) = &s.content
        && let Some(overlay) = super::widget_gallery_grid::render_gallery_drag_overlay(
            s,
            gal,
            dark,
            s.reduce_transparency,
        )
    {
        wrapped = wrapped.child(overlay);
    }
    wrapped
}

/// Pure declarative view builder for the Tahoe top-right mini Volume HUD capsule.
pub fn build_volume_hud_tree(level: u8, muted: bool, locale: UiLocale, dark: bool) -> El {
    let strings = locale.strings();
    let clamped = level.min(100);
    let primary = fg_primary(dark);
    let secondary = fg_secondary(dark);
    let icon_color = if muted {
        destructive_red()
    } else {
        primary
    };
    let glyph = if muted || clamped == 0 {
        &SPEAKER_MUTED_ICON
    } else {
        &SPEAKER_ICON
    };

    // Track width = total width - outer pad_x*2 - icon(16) - row_gap(10).
    let track_w = (VOLUME_HUD_WIDTH_DIP - VOLUME_HUD_PAD_X_DIP * 2.0 - VOLUME_HUD_ICON_SIZE_DIP - 10.0)
        .max(24.0);
    let fill_w = if muted || clamped == 0 {
        0.0
    } else {
        (track_w * (f32::from(clamped) / 100.0)).clamp(VOLUME_HUD_TRACK_HEIGHT_DIP, track_w)
    };
    let value_label = if muted {
        strings.hud_muted.to_string()
    } else {
        format!("{clamped}%")
    };

    row()
        .key("popover-volume-hud")
        .w_full()
        .h_full()
        .px(VOLUME_HUD_PAD_X_DIP)
        .py(VOLUME_HUD_PAD_Y_DIP)
        .gap(10.0)
        .center_y()
        .child(
            el().key("volume-hud-icon")
                .size(VOLUME_HUD_ICON_SIZE_DIP, VOLUME_HUD_ICON_SIZE_DIP)
                .radius(VOLUME_HUD_ICON_BOX_RADIUS_DIP)
                .center()
                .child(icon(glyph, VOLUME_HUD_ICON_SIZE_DIP).color(icon_color)),
        )
        .child(
            col()
                .key("volume-hud-meter")
                .grow(1.0)
                .gap(5.0)
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .child(
                            text(strings.hud_volume)
                                .key("volume-hud-title")
                                .font(TextStyle::new(11.0, 600.0))
                                .color(primary),
                        )
                        .child(spacer())
                        .child(
                            text(value_label)
                                .key("volume-hud-value")
                                .font(TextStyle::new(11.0, 560.0).features("'tnum' 1"))
                                .color(if muted { destructive_red() } else { secondary }),
                        ),
                )
                .child(
                    el().key("volume-hud-track")
                        .w(track_w)
                        .h(VOLUME_HUD_TRACK_HEIGHT_DIP)
                        .radius(VOLUME_HUD_TRACK_RADIUS_DIP)
                        .fill(cc_slider_trough(dark))
                        .children((fill_w > 0.0).then(|| {
                            el().key("volume-hud-fill")
                                .size(fill_w, VOLUME_HUD_TRACK_HEIGHT_DIP)
                                .radius(VOLUME_HUD_TRACK_RADIUS_DIP)
                                .fill(primary)
                        })),
                ),
        )
}

fn tooltip_body(label: &str, dark: bool) -> El {
    row()
        .key("popover-tooltip-body")
        .w_full()
        .h_full()
        .px(10.0)
        .center()
        .child(
            text(label)
                .key("popover-tooltip-text")
                .truncate()
                .font(TextStyle::new(12.0, 500.0))
                .color(fg_primary(dark)),
        )
}


fn about_pc_body(about: &AboutPcState, dark: bool) -> El {
    let strings = about.locale.strings();
    let primary = fg_primary(dark);
    let secondary = fg_secondary(dark);
    let muted = fg_muted(dark);
    let sep = popover_separator(dark);
    let hover_bg = popover_hover_fill(dark);

    let spec_row = |label: &'static str, value: &str| {
        row()
            .w_full()
            .h(20.0)
            .gap(10.0)
            .center_y()
            .child(
                text(label)
                    .w(74.0)
                    .font(TextStyle::new(11.5, 560.0))
                    .color(muted),
            )
            .child(
                text(value)
                    .grow(1.0)
                    .shrink()
                    .truncate()
                    .font(TextStyle::new(12.0, 500.0))
                    .color(secondary),
            )
    };

    let os_summary = if about.os_build.trim().is_empty() {
        about.os_name.clone()
    } else {
        format!("{} ({})", about.os_name, about.os_build)
    };

    col()
        .key("popover-about-pc")
        .w_full()
        .h_full()
        .padding(16.0)
        .gap(8.0)
        .items_center()
        .child(
            el().size(42.0, 42.0)
                .center()
                .radius(12.0)
                .continuous_corners()
                .gradient(
                    srgb_rgba(68, 154, 255, 0.94),
                    srgb_rgba(24, 92, 214, 0.94),
                )
                .border(1.0, Color::WHITE.alpha(0.22))
                .child(icon(&PC_MONITOR_ICON, 21.0).color(Color::WHITE)),
        )
        .child(
            col()
                .items_center()
                .gap(2.0)
                .child(
                    text(strings.about_title)
                        .font(TextStyle::new(15.0, 680.0))
                        .color(primary),
                )
                .child(
                    text(about.os_name.as_str())
                        .font(TextStyle::new(11.5, 480.0))
                        .color(muted),
                ),
        )
        .child(el().w_full().h(1.0).fill(sep))
        .child(
            col()
                .w_full()
                .gap(4.0)
                .child(spec_row(strings.about_system, &os_summary))
                .child(spec_row(strings.about_processor, &about.cpu_name))
                .child(spec_row(strings.about_memory, &about.ram_summary))
                .child(spec_row(strings.about_graphics, &about.gpu_name)),
        )
        .child(spacer())
        .child(
            row()
                .key("about-pc-dismiss")
                .role("button")
                .label(strings.about_done)
                .h(26.0)
                .px(18.0)
                .center()
                .radius(7.0)
                .continuous_corners()
                .fill(Color::WHITE.alpha(0.12))
                .hover(hover_bg)
                .on_press(|state: &mut PopoverState| {
                    state
                        .callbacks
                        .emit_action(super::model::PopoverAction::Dismiss);
                })
                .child(
                    text(strings.about_done)
                        .font(TextStyle::new(12.0, 580.0))
                        .color(primary),
                ),
        )
}
