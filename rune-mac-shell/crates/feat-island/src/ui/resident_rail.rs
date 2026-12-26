//! Vertical edge micro-rail renderer (`render_vertical_resident_slots`) for `LeftVertical` and
//! `RightVertical` NanoIsland docks.

use macos_kit::icons::MacIcon;
use rune::{El, Spring, col, el, icon, row};
use shell_island_core::IslandResidentKind;
use shell_ui::colors::{IslandPalette, island_rgb_color};

use super::capsule::render_waveform_bars;
use super::host_handlers::{island_main_drag, island_press};
use super::im_wing::total_im_unread;
use super::pet_render::render_pet_face_slot;
use super::resident_bar::{
    badge_count_text, bt_device_tint_pct, expand_only, live_activity_icon, open_page_and_expand,
    privacy_dots, select_visible_vertical_slots, slot_label, tnum_text,
};
use super::state::{
    ISLAND_PAGE_AI_QUOTA, ISLAND_PAGE_CALENDAR, ISLAND_PAGE_DEVICES, ISLAND_PAGE_MEDIA,
    ISLAND_PAGE_MESSAGES, ISLAND_PAGE_NETWORK, ISLAND_PAGE_PERFORMANCE, ISLAND_PAGE_PRIVACY,
    ISLAND_PAGE_TODOS, NanoIslandState,
};

/// Renders the vertical stacked micro-rail for `LeftVertical` and `RightVertical` docks within
/// `avail_h_dip` DIP height budget.
pub fn render_vertical_resident_slots(
    s: &NanoIslandState,
    avail_h_dip: f32,
    palette: &IslandPalette,
) -> El {
    let mut stack = col()
        .key("island-vertical-resident-bar")
        .w_full()
        .h_full()
        .py(8.0)
        .gap(6.0)
        .center()
        .motion(Spring::NONE);
    let mut rendered = 0usize;
    for kind in select_visible_vertical_slots(s, avail_h_dip) {
        if let Some(slot) = render_vertical_slot(s, kind, palette) {
            stack = stack.child(slot);
            rendered += 1;
        }
    }
    if rendered == 0 {
        stack = stack.child(
            el().key("island-vertical-resident-idle")
                .size(24.0, 24.0)
                .center()
                .child(icon(&MacIcon::ISLAND_PILL, 14.0).color(palette.text_secondary)),
        );
    }
    stack
}

fn vchip_shell(key: &'static str, label: &'static str, palette: &IslandPalette) -> El {
    col()
        .key(key)
        .role("button")
        .label(label)
        .w(36.0)
        .py(3.0)
        .gap(2.0)
        .radius(8.0)
        .continuous_corners()
        .hover(palette.pill_button_bg)
        .center()
        .hit()
        .on_drag_handler(island_main_drag())
        .motion(Spring::NONE)
}

fn vslot_badge(
    key: &'static str,
    label: &'static str,
    glyph_el: El,
    val_el: El,
    palette: &IslandPalette,
) -> El {
    vchip_shell(key, label, palette).child(glyph_el).child(val_el)
}

fn render_vertical_slot(
    s: &NanoIslandState,
    kind: IslandResidentKind,
    palette: &IslandPalette,
) -> Option<El> {
    let lbl = slot_label(s.locale, kind);
    match kind {
        IslandResidentKind::Pet => (s.v2.show_resident_pet && s.has_any_v2_module())
            .then(|| render_pet_face_slot(s, lbl, palette, true)),
        IslandResidentKind::Privacy => Some(
            vchip_shell("island-vslot-privacy", lbl, palette)
                .child(privacy_dots(s, palette, "island-v-privacy")?)
                .on_press(island_press(|st, tx| {
                    open_page_and_expand(st, ISLAND_PAGE_PRIVACY, tx)
                })),
        ),
        IslandResidentKind::ImUnread => {
            if s.v2.show_im_side_wing {
                return None;
            }
            let total = total_im_unread(s);
            (total > 0).then(|| {
                vslot_badge(
                    "island-vslot-im",
                    lbl,
                    icon(&MacIcon::MESSAGE_DOT, 12.0).color(palette.accent_im),
                    tnum_text(badge_count_text(total), 10.5, 680.0, palette.accent_danger),
                    palette,
                )
                .on_press(island_press(|st, tx| {
                    open_page_and_expand(st, ISLAND_PAGE_MESSAGES, tx)
                }))
            })
        }
        IslandResidentKind::Clock => {
            let c = s.hub.clock_text.trim();
            (s.v2.show_resident_clock && !c.is_empty()).then(|| {
                let mut shell = vchip_shell("island-vslot-clock", lbl, palette).gap(0.5);
                if let Some((hh, mm)) = c.split_once(':') {
                    shell = shell
                        .child(tnum_text(hh.trim(), 10.0, 660.0, palette.text_primary))
                        .child(tnum_text(mm.trim(), 9.5, 560.0, palette.text_secondary));
                } else {
                    shell = shell.child(
                        tnum_text(c, 9.5, 620.0, palette.text_primary)
                            .truncate()
                            .max_w(36.0),
                    );
                }
                shell.on_press(island_press(|st, tx| {
                    open_page_and_expand(st, ISLAND_PAGE_CALENDAR, tx)
                }))
            })
        }
        IslandResidentKind::Weather => {
            let w = s.hub.weather_text.trim();
            (s.v2.show_resident_weather && !w.is_empty()).then(|| {
                let compact_w = w.split_whitespace().next().unwrap_or(w);
                vslot_badge(
                    "island-vslot-weather",
                    lbl,
                    icon(&MacIcon::SUN, 11.5).color(palette.accent_timer),
                    tnum_text(compact_w, 9.5, 560.0, palette.text_secondary)
                        .truncate()
                        .max_w(36.0),
                    palette,
                )
                .on_press(island_press(|st, tx| {
                    open_page_and_expand(st, ISLAND_PAGE_CALENDAR, tx)
                }))
            })
        }
        IslandResidentKind::AiQuota => vslot_ai_quota(s, lbl, palette),
        IslandResidentKind::MediaLyric => {
            if !s.v2.show_resident_music_wave {
                return None;
            }
            let m = s.media.as_ref().filter(|m| m.playing)?;
            Some(
                vchip_shell("island-vslot-media", lbl, palette)
                    .child(render_waveform_bars(
                        m.audio_levels,
                        s.waveform_phase,
                        m.playing,
                        s.reduce_motion,
                        14.0,
                        palette.waveform_bar,
                    ))
                    .on_press(island_press(|st, tx| {
                        open_page_and_expand(st, ISLAND_PAGE_MEDIA, tx)
                    })),
            )
        }
        IslandResidentKind::Focus => {
            if !s.v2.show_resident_focus {
                return None;
            }
            let rem = s.hub.focus_remaining_text.trim();
            (!rem.is_empty()).then(|| {
                vslot_badge(
                    "island-vslot-focus",
                    lbl,
                    icon(&MacIcon::TIMER_RING, 11.5).color(palette.accent_timer),
                    tnum_text(rem, 9.5, 640.0, palette.accent_timer)
                        .truncate()
                        .max_w(36.0),
                    palette,
                )
                .on_press(island_press(|st, tx| {
                    open_page_and_expand(st, ISLAND_PAGE_TODOS, tx)
                }))
            })
        }
        IslandResidentKind::Performance => vslot_performance(s, lbl, palette),
        IslandResidentKind::Bluetooth => vslot_bluetooth(s, lbl, palette),
        IslandResidentKind::LiveActivity => vslot_live_activity(s, lbl, palette),
    }
}

fn vslot_ai_quota(s: &NanoIslandState, lbl: &'static str, palette: &IslandPalette) -> Option<El> {
    if !s.v2.show_resident_ai {
        return None;
    }
    let mut dots = row().gap(3.0).center();
    let mut count = 0usize;
    for (idx, q) in s
        .hub
        .ai
        .quotas
        .iter()
        .filter(|q| q.pin_on_resident_bar)
        .take(3)
        .enumerate()
    {
        dots = dots.child(
            el().key(format!("island-vslot-ai-dot-{idx}"))
                .size(6.0, 6.0)
                .radius(3.0)
                .fill(island_rgb_color(q.accent_rgb, 0.95)),
        );
        count += 1;
    }
    (count > 0).then(|| {
        vslot_badge(
            "island-vslot-ai",
            lbl,
            icon(&MacIcon::SPARKLES_AI, 11.5).color(palette.accent_ai),
            dots,
            palette,
        )
        .on_press(island_press(|st, tx| {
            open_page_and_expand(st, ISLAND_PAGE_AI_QUOTA, tx)
        }))
    })
}

fn vslot_performance(
    s: &NanoIslandState,
    lbl: &'static str,
    palette: &IslandPalette,
) -> Option<El> {
    if !s.v2.show_resident_performance {
        return None;
    }
    if !s.v2.enable_performance && !(s.config.show_network_speed && s.network.is_some()) {
        return None;
    }
    let cpu = if s.hub.perf.cpu_percent.is_finite() {
        s.hub.perf.cpu_percent.clamp(0.0, 100.0)
    } else {
        0.0
    };
    Some(
        vslot_badge(
            "island-vslot-perf",
            lbl,
            icon(&MacIcon::CPU_PERF, 11.5).color(palette.accent_hud),
            tnum_text(format!("{cpu:.0}%"), 10.5, 600.0, palette.text_secondary),
            palette,
        )
        .on_press(island_press(|st, tx| {
            let target = if st.v2.enable_performance {
                ISLAND_PAGE_PERFORMANCE
            } else {
                ISLAND_PAGE_NETWORK
            };
            open_page_and_expand(st, target, tx);
        })),
    )
}

fn vslot_bluetooth(s: &NanoIslandState, lbl: &'static str, palette: &IslandPalette) -> Option<El> {
    if !s.v2.show_resident_bluetooth {
        return None;
    }
    let dev = s
        .hub
        .devices
        .wireless_devices
        .iter()
        .find(|d| d.pin_on_resident_bar && d.connected)?;
    let (tint, pct) = bt_device_tint_pct(dev, palette);
    Some(
        vslot_badge(
            "island-vslot-bt",
            lbl,
            icon(super::pages::devices::wireless_device_icon(dev), 11.5).color(tint),
            tnum_text(pct, 10.5, 600.0, tint),
            palette,
        )
        .on_press(island_press(|st, tx| {
            open_page_and_expand(st, ISLAND_PAGE_DEVICES, tx)
        })),
    )
}

fn vslot_live_activity(
    s: &NanoIslandState,
    lbl: &'static str,
    palette: &IslandPalette,
) -> Option<El> {
    if !s.v2.show_resident_live_activity {
        return None;
    }
    let act = s.hub.live_activities.first()?;
    let ratio = if act.progress_01.is_finite() {
        act.progress_01.clamp(0.0, 1.0)
    } else {
        0.0
    };
    Some(
        vslot_badge(
            "island-vslot-live",
            lbl,
            icon(live_activity_icon(act.kind), 11.5).color(palette.accent_hud),
            tnum_text(
                format!("{}%", (ratio * 100.0).round() as u32),
                10.5,
                620.0,
                palette.text_primary,
            ),
            palette,
        )
        .on_press(island_press(expand_only)),
    )
}
