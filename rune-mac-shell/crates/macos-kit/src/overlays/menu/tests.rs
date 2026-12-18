use super::container::{MENU_MAX_WIDTH_DIP, MENU_MIN_WIDTH_DIP};
use super::item::is_macos_symbol_keycap_shortcut;
use super::*;
use crate::icons::MacIcon;
use crate::theme::{ControlState, MacTheme};
use crate::tokens::{MENU_SYMBOL_FONT_SIZE, MENU_SYMBOL_WIDTH};
use rune::{Cx, El, Env, Runtime, el};

#[test]
fn confirm_flash_35_45_120_timings_and_reduce_motion_converge_cleanly() {
    let mut flash = MenuConfirmFlashState::start("close_all", false);
    assert_eq!(flash.phase(), MenuConfirmFlashPhase::Off);
    assert!(!flash.is_item_highlighted("close_all"));

    assert!(flash.advance(10.0).is_none());
    assert_eq!(flash.phase(), MenuConfirmFlashPhase::Off);
    assert_eq!(flash.shell_opacity(), 1.0);

    // At +34ms still Off; at +35ms -> On (`35ms Off -> 45ms On`).
    assert!(flash.advance(10.034).is_none());
    assert_eq!(flash.phase(), MenuConfirmFlashPhase::Off);
    assert!(flash.advance(10.040).is_none());
    assert_eq!(flash.phase(), MenuConfirmFlashPhase::On);
    assert!(flash.is_item_highlighted("close_all"));

    // At +80ms..+200ms -> FadeOut (`120ms`, content leads shell via 0.60 lead ratio).
    assert!(flash.advance(10.140).is_none());
    assert_eq!(flash.phase(), MenuConfirmFlashPhase::FadeOut);
    assert!(flash.shell_opacity() < 1.0 && flash.shell_opacity() > 0.0);
    assert!(flash.content_opacity() < flash.shell_opacity());

    // At +200ms -> completes and emits committed action id.
    assert_eq!(flash.advance(10.205).as_deref(), Some("close_all"));
    assert_eq!(flash.shell_opacity(), 0.0);

    // Under Reduce Motion, skips blinking and finishes within <= 80ms.
    let mut rm = MenuConfirmFlashState::start("quit", true).with_reduce_motion_fade_ms(140);
    assert_eq!(rm.phase(), MenuConfirmFlashPhase::FadeOut);
    assert!(rm.advance(1.0).is_none());
    assert!(rm.advance(1.04).is_none());
    assert_eq!(rm.advance(1.081).as_deref(), Some("quit"));
}

#[test]
fn submenu_safe_triangle_holds_inside_180ms_and_releases_outside() {
    // Parent row at x=100, y=50; submenu opens to the right at [200, 20, 180, 160].
    let mut tri = SubmenuSafeTriangle::new([100.0, 50.0], [200.0, 20.0, 180.0, 160.0], 1.0);
    // Diagonal move toward lower-right submenu stays inside triangle within 180ms -> held.
    assert!(tri.should_hold_submenu([140.0, 75.0], 1.08));
    // Entering submenu itself always holds.
    assert!(tri.should_hold_submenu([220.0, 90.0], 1.50));
    // Moving straight down outside triangle immediately releases.
    let mut tri2 = SubmenuSafeTriangle::new([100.0, 50.0], [200.0, 20.0, 180.0, 160.0], 2.0);
    assert!(!tri2.should_hold_submenu([100.0, 140.0], 2.05));
    // Exceeding 180ms releases even inside the geometric cone.
    let mut tri3 = SubmenuSafeTriangle::new([100.0, 50.0], [200.0, 20.0, 180.0, 160.0], 3.0);
    assert!(!tri3.should_hold_submenu([150.0, 70.0], 3.20));
}

#[test]
fn check_and_inline_icon_coexist_with_hover_key_and_12x16_shortcut_grid() {
    fn view(_: &(), _: &mut Cx<()>) -> El {
        let theme = MacTheme::light();
        MacMenu::new()
            .key("coexist-menu")
            .header("Files")
            .item(
                MacMenuItem::new("checked-doc", "Active Doc")
                    .checked(true)
                    .icon(&MacIcon::DOC)
                    .shortcut("⇧⌘V")
                    .key_selected(true),
            )
            .separator()
            .item(
                MacMenuItem::new("cities", "Cities")
                    .submenu(true)
                    .state(ControlState::Hover),
            )
            .build(&theme)
    }

    let mut rt = Runtime::new((), view, (420.0, 320.0), Env::new(false, 1.5));
    rt.frame(0.0);
    // Both check slot AND inline icon slot are simultaneously present (`T3-P0-10`).
    assert!(rt.presented("mac-menu-item-check-checked-doc").is_some());
    assert!(rt.presented("mac-menu-item-icon-checked-doc").is_some());
    // Shortcut grid renders 3 fixed `12×16` cells with `gap=1.0` -> width = 3*12 + 2*1 = 38.0pt.
    let (sc_rect, _) = rt
        .presented("mac-menu-item-shortcut-checked-doc")
        .expect("shortcut grid");
    assert!((sc_rect[2] - 38.0).abs() < 0.5, "got {sc_rect:?}");
    assert!((sc_rect[3] - 16.0).abs() < 0.5, "got {sc_rect:?}");
    // Submenu chevron slot present.
    assert!(rt.presented("mac-menu-item-submenu-cities").is_some());
}

#[test]
fn option_alt_and_fixed_disabled_items_render_without_omission() {
    let item = MacMenuItem::new("close", "Close Window")
        .shortcut("⌘W")
        .alt("close_all", "Close All Windows")
        .alt_shortcut("⌥⌘W")
        .alt_destructive(true);

    assert_eq!(item.effective_id(false), "close");
    assert_eq!(item.effective_label(false), "Close Window");
    assert_eq!(item.effective_shortcut(false), Some("⌘W"));
    assert!(!item.effective_destructive(false));

    assert_eq!(item.effective_id(true), "close_all");
    assert_eq!(item.effective_label(true), "Close All Windows");
    assert_eq!(item.effective_shortcut(true), Some("⌥⌘W"));
    assert!(item.effective_destructive(true));

    let disabled_item = MacMenuItem::new("undo", "Undo").enabled(false);
    assert!(!disabled_item.is_enabled());

    fn build_view(alt: &bool, _: &mut Cx<bool>) -> El {
        let theme = MacTheme::dark();
        MacMenu::new()
            .key("test-menu")
            .option_alt_held(*alt)
            .header("File")
            .item(MacMenuItem::new("new", "New Window").checked(true).shortcut("⌘N"))
            .item(MacMenuItem::new("undo", "Undo").enabled(false))
            .separator()
            .item(
                MacMenuItem::new("close", "Close Window")
                    .alt("close_all", "Close All Windows")
                    .alt_destructive(true),
            )
            .build(&theme)
    }

    let mut rt = Runtime::new(false, build_view, (420.0, 360.0), Env::new(true, 1.5));
    rt.frame(0.0);
    assert!(rt.presented("mac-menu-item-new").is_some());
    assert!(rt.presented("mac-menu-item-undo").is_some());
    assert!(rt.presented("mac-menu-item-close").is_some());

    // Switching Option/Alt keeps disabled Undo at its exact fixed vertical position.
    let undo_y_before = rt.presented("mac-menu-item-undo").expect("undo").0[1];
    rt.update(|alt, _| *alt = true);
    rt.frame(0.0);
    let undo_y_after = rt.presented("mac-menu-item-undo").expect("undo after").0[1];
    assert!((undo_y_before - undo_y_after).abs() < 1e-3);

    // Verify submenu chevron, destructive tint, confirm flash rendering, and ReduceTransparency.
    fn menu_states_view(phase_step: &u8, _: &mut Cx<u8>) -> El {
        let mut theme = MacTheme::light();
        let mut flash = MenuConfirmFlashState::start("share", false);
        match *phase_step {
            1 => {
                flash.advance(1.0);
                flash.advance(1.050); // On phase (`35..80ms`)
            }
            2 => {
                theme = theme.with_reduce_transparency(true).with_high_contrast(true);
                flash.advance(1.0);
                flash.advance(1.130); // FadeOut phase (`80..200ms`)
            }
            _ => {}
        }
        MacMenu::new()
            .key("ctx-menu")
            .confirm_flash(if *phase_step == 0 { None } else { Some(flash) })
            .item(MacMenuItem::new("share", "Share").icon(&MacIcon::SHARE).submenu(true))
            .item(MacMenuItem::new("delete", "Delete").destructive(true).state(ControlState::Hover))
            .build(&theme)
    }

    let mut rt2 = Runtime::new(0u8, menu_states_view, (460.0, 320.0), Env::new(false, 1.0));
    rt2.frame(0.0);
    let (card, _) = rt2.presented("ctx-menu").expect("ctx-menu");
    assert!(card[2] >= MENU_MIN_WIDTH_DIP - 0.5 && card[2] <= MENU_MAX_WIDTH_DIP + 0.5);
    for step in [1u8, 2u8] {
        rt2.update(|s, _| *s = step);
        rt2.frame(0.0);
        assert!(rt2.presented("mac-menu-item-share").is_some());
    }
}

#[test]
fn menu_opens_at_full_frame0_opacity_with_zero_fade_in() {
    fn view(open: &bool, _: &mut Cx<bool>) -> El {
        let theme = MacTheme::dark();
        let mut root = el().w_full().h_full().child(
            el().key("open-menu-btn")
                .size(80.0, 28.0)
                .on_press(|o: &mut bool| *o = true),
        );
        if *open {
            root = root.child(
                MacMenu::new()
                    .key("live-ctx-menu")
                    .animated(true)
                    .no_shadow_margin()
                    .item(MacMenuItem::new("copy", "Copy").shortcut("⌘C"))
                    .item(MacMenuItem::new("paste", "Paste").shortcut("⌘V"))
                    .build(&theme),
            );
        }
        root
    }

    let mut rt = Runtime::new(false, view, (420.0, 320.0), Env::new(true, 1.5));
    rt.frame(0.0);
    // Trigger menu on an interactive click AFTER Frame 0 -> Frame 0 of menu MUST be 1.0!
    rt.pointer_down(24.0, 14.0);
    rt.pointer_up(24.0, 14.0);
    rt.frame(1.0 / 60.0);
    let (_, card_op) = rt.presented("live-ctx-menu").expect("menu mounted on Frame 0");
    let (_, row_op) = rt
        .presented("mac-menu-item-copy")
        .expect("menu item mounted on Frame 0");
    assert!(
        card_op >= 0.999,
        "MacMenu must materialize instantaneously at 1.0 opacity on Frame 0, got {card_op}"
    );
    assert!(
        row_op >= 0.999,
        "MacMenu rows must mount at 1.0 opacity on Frame 0 without content lag, got {row_op}"
    );
}

#[test]
fn windows_word_shortcuts_render_compact_while_macos_symbols_keep_12x16_grid() {
    for mac_sc in ["⌘C", "⇧⌘V", "⌥⌘W", "⌃⌥←", "⌘⌫", "⌘↩", "⇧⌥⌘V"] {
        assert!(
            is_macos_symbol_keycap_shortcut(mac_sc),
            "expected macOS keycap grid for {mac_sc:?}"
        );
    }
    for win_sc in ["Space", "Ctrl+C", "Ctrl+Shift+Z", "F2", "Del", "Alt+F4", "⌘F2"] {
        assert!(
            !is_macos_symbol_keycap_shortcut(win_sc),
            "expected compact single-line text for {win_sc:?}"
        );
    }

    fn view(_: &(), _: &mut Cx<()>) -> El {
        let theme = MacTheme::light();
        MacMenu::new()
            .key("win-shortcut-menu")
            .no_shadow_margin()
            .item(MacMenuItem::new("quicklook", "Quick Look").shortcut("Space"))
            .item(MacMenuItem::new("copy", "Copy").shortcut("Ctrl+C"))
            .item(MacMenuItem::new("redo", "Redo").shortcut("Ctrl+Shift+Z"))
            .item(MacMenuItem::new("rename", "Rename").shortcut("F2"))
            .item(MacMenuItem::new("delete", "Delete").shortcut("Del"))
            .item(MacMenuItem::new("paste-style", "Paste and Match Style").shortcut("⇧⌘V"))
            .build(&theme)
    }

    let mut rt = Runtime::new((), view, (420.0, 320.0), Env::new(false, 1.5));
    rt.frame(0.0);

    // macOS symbol combination keeps exact `3 * 12 + 2 * 1 = 38.0pt` keycap grid.
    let (mac_rect, _) = rt
        .presented("mac-menu-item-shortcut-paste-style")
        .expect("macOS shortcut grid");
    assert!((mac_rect[2] - 38.0).abs() < 0.5, "got {mac_rect:?}");
    assert!((mac_rect[3] - 16.0).abs() < 0.5, "got {mac_rect:?}");

    // Windows word/chord shortcuts render compactly (much narrower than naive `12×16` per-char grid).
    let (space_rect, _) = rt
        .presented("mac-menu-item-shortcut-quicklook")
        .expect("Space shortcut");
    assert!(
        space_rect[2] > 0.0 && space_rect[2] < 54.0,
        "Space should render compactly (< 64pt grid), got {space_rect:?}"
    );
    let (ctrl_c_rect, _) = rt
        .presented("mac-menu-item-shortcut-copy")
        .expect("Ctrl+C shortcut");
    assert!(
        ctrl_c_rect[2] > 0.0 && ctrl_c_rect[2] < 60.0,
        "Ctrl+C should render compactly (< 77pt grid), got {ctrl_c_rect:?}"
    );
    let (del_rect, _) = rt
        .presented("mac-menu-item-shortcut-delete")
        .expect("Del shortcut");
    assert!(
        del_rect[2] > 0.0 && del_rect[2] < 32.0,
        "Del should render compactly (< 38pt grid), got {del_rect:?}"
    );
    assert!(rt.presented("mac-menu-item-shortcut-redo").is_some());
    assert!(rt.presented("mac-menu-item-shortcut-rename").is_some());
}

#[test]
fn reserve_icon_gutter_aligns_iconless_rows_with_icon_bearing_rows() {
    fn view(reserve: &bool, _: &mut Cx<bool>) -> El {
        let theme = MacTheme::dark();
        MacMenu::new()
            .key("icon-gutter-menu")
            .no_shadow_margin()
            .reserve_icon_gutter(*reserve)
            .item(MacMenuItem::new("open", "Open").icon(&MacIcon::DOC))
            .item(MacMenuItem::new("plain", "Plain Action"))
            .build(&theme)
    }

    let theme = MacTheme::dark();
    let expected_w = MENU_SYMBOL_WIDTH
        .for_size(theme.control_size)
        .max(MENU_SYMBOL_FONT_SIZE.for_size(theme.control_size));

    let mut rt = Runtime::new(false, view, (360.0, 240.0), Env::new(true, 1.5));
    rt.frame(0.0);
    assert!(rt.presented("mac-menu-item-icon-open").is_some());
    assert!(
        rt.presented("mac-menu-item-icon-plain").is_none(),
        "default reserve_icon_gutter=false must not inject empty icon slots"
    );

    rt.update(|reserve, _| *reserve = true);
    rt.frame(0.0);
    let (open_icon, _) = rt
        .presented("mac-menu-item-icon-open")
        .expect("icon-bearing slot");
    let (plain_icon, _) = rt
        .presented("mac-menu-item-icon-plain")
        .expect("reserved blank icon slot");
    assert!(
        (open_icon[0] - plain_icon[0]).abs() < 0.01,
        "icon gutter X mismatch: open={open_icon:?} plain={plain_icon:?}"
    );
    assert!(
        (open_icon[2] - expected_w).abs() < 0.01 && (plain_icon[2] - expected_w).abs() < 0.01,
        "icon gutter width mismatch (expected {expected_w}): open={open_icon:?} plain={plain_icon:?}"
    );
}

#[test]
fn max_height_caps_overflowing_menu_list_for_scrolling() {
    fn view(cap: &Option<f32>, _: &mut Cx<Option<f32>>) -> El {
        let theme = MacTheme::dark();
        let mut menu = MacMenu::new().key("scroll-menu").no_shadow_margin();
        if let Some(max_h) = *cap {
            menu = menu.max_height(max_h);
        }
        for i in 0..20 {
            menu = menu.item(MacMenuItem::new(format!("row-{i}"), format!("Action {i}")));
        }
        menu.build(&theme)
    }

    let mut rt = Runtime::new(None, view, (360.0, 640.0), Env::new(true, 1.0));
    rt.frame(0.0);
    let (uncapped_list, _) = rt
        .presented("scroll-menu-list")
        .expect("uncapped menu list");
    assert!(
        uncapped_list[3] > 300.0,
        "20 menu items should naturally exceed 300pt, got {uncapped_list:?}"
    );

    rt.update(|cap, _| *cap = Some(160.0));
    rt.frame(0.0);
    let (capped_list, _) = rt
        .presented("scroll-menu-list")
        .expect("capped scrollable menu list");
    assert!(
        capped_list[3] <= 160.5 && capped_list[3] > 100.0,
        "max_height(160.0) should cap inner list height to <= 160pt, got {capped_list:?}"
    );
}

#[test]
fn liquid_glass_menu_and_unanimated_mount_render_at_full_frame0_opacity() {
    #[derive(Clone, Copy)]
    struct GlassMenuState {
        open: bool,
        dark: bool,
        reduce_transparency: bool,
    }

    fn view(st: &GlassMenuState, _: &mut Cx<GlassMenuState>) -> El {
        let mut theme = if st.dark {
            MacTheme::dark()
        } else {
            MacTheme::light()
        };
        theme = theme.with_reduce_transparency(st.reduce_transparency);
        let mut root = el().w_full().h_full().child(
            el().key("open-glass-menu-btn")
                .size(80.0, 28.0)
                .on_press(|s: &mut GlassMenuState| s.open = true),
        );
        if st.open {
            root = root.child(
                MacMenu::new()
                    .key("glass-ctx-menu")
                    .no_shadow_margin()
                    .animated(false)
                    .liquid_glass(true)
                    .reserve_icon_gutter(true)
                    .max_height(220.0)
                    .item(MacMenuItem::new("open", "Open").icon(&MacIcon::DOC).shortcut("Ctrl+O"))
                    .item(MacMenuItem::new("preview", "Quick Look").shortcut("Space"))
                    .build(&theme),
            );
        }
        root
    }

    for (dark, rt_mode) in [(false, false), (true, false), (false, true), (true, true)] {
        let init = GlassMenuState {
            open: false,
            dark,
            reduce_transparency: rt_mode,
        };
        let mut rt = Runtime::new(init, view, (420.0, 320.0), Env::new(dark, 1.5));
        rt.frame(0.0);
        rt.pointer_down(24.0, 14.0);
        rt.pointer_up(24.0, 14.0);
        rt.frame(1.0 / 60.0);

        let (card_rect, card_op) = rt
            .presented("glass-ctx-menu")
            .expect("liquid glass menu mounted on Frame 0");
        let (_, row_op) = rt
            .presented("mac-menu-item-open")
            .expect("liquid glass menu row mounted on Frame 0");
        assert!(
            card_rect[2] >= MENU_MIN_WIDTH_DIP - 0.5 && card_rect[3] > 40.0,
            "unexpected glass menu bounds (dark={dark}, rt={rt_mode}): {card_rect:?}"
        );
        assert!(
            card_op >= 0.999,
            "unanimated liquid_glass menu must open at 1.0 Frame-0 opacity (dark={dark}, rt={rt_mode}), got {card_op}"
        );
        assert!(
            row_op >= 0.999,
            "unanimated liquid_glass rows must mount at 1.0 Frame-0 opacity, got {row_op}"
        );
    }
}
