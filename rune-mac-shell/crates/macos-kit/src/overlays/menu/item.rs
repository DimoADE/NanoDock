//! [`MacMenuItem`] row builder and dual hover / keycap shortcut rendering.

use rune::{
    Anim, Color, El, Icon, Pixels, Spring, SurfaceFit, TextStyle, Transition, Tx, el, icon, row,
    spacer, text,
};

use crate::icons::MacIcon;
use crate::theme::{ControlState, MacTheme};
use crate::tokens::typography::{FONT_WEIGHT_MEDIUM, MacTextStyleExt};
use crate::tokens::{
    MENU_FONT_SIZE, MENU_HEIGHT, MENU_ITEM_RADIUS_DIP, MENU_SYMBOL_FONT_SIZE, MENU_SYMBOL_WIDTH,
    MacAccent, srgb_hex, srgb_rgba,
};

use super::container::MacMenuEntry;
use super::interaction::{MenuConfirmFlashPhase, MenuConfirmFlashState};

/// Horizontal text padding inside each menu item pill (`5 + 7 = 12pt` from outer edge).
pub(super) const MENU_ROW_PAD_X_DIP: f32 = 7.0;
/// Dedicated leading checkmark column width (`14.0pt` + `4.0pt` = `18pt` gutter) when any item is
/// checkable: checked draws `✓`, unchecked stays completely blank (never an empty circle).
pub(super) const MENU_CHECK_COLUMN_W_DIP: f32 = 14.0;
/// Fixed per-keycap slot dimensions for `_Shortcuts` (`483:7601`: `12 × 16`, `gap = 1.0`).
const MENU_SHORTCUT_CELL_W_DIP: f32 = 12.0;
const MENU_SHORTCUT_CELL_H_DIP: f32 = 16.0;
const MENU_SHORTCUT_CELL_GAP_DIP: f32 = 1.0;

/// macOS symbolic keycap glyphs that render in the fixed `12×16` Figma keycap grid.
const MACOS_SHORTCUT_SYMBOLS: &[char] = &[
    '⌘', '⇧', '⌥', '⌃', '⌫', '↩', '⌦', '⎋', '⇥', '␣', '⌤', '↑', '↓', '←', '→',
];

/// Returns `true` for compact macOS symbol shortcuts (e.g. `⌘C`, `⇧⌘V`, `⌃⌥←`) that use the
/// fixed `12×16` per-keycap grid, and `false` for Windows-style multi-character chords/words
/// (e.g. `Ctrl+C`, `Ctrl+Shift+Z`, `Space`, `F2`, `Del`) which render as tight single-line text.
pub(super) fn is_macos_symbol_keycap_shortcut(sc: &str) -> bool {
    let char_count = sc.chars().count();
    if char_count == 0 || char_count > 4 || sc.contains('+') {
        return false;
    }
    if !sc.chars().any(|c| MACOS_SHORTCUT_SYMBOLS.contains(&c)) {
        return false;
    }
    let mut ascii_run = 0usize;
    for ch in sc.chars() {
        if ch.is_ascii_alphanumeric() {
            ascii_run += 1;
            if ascii_run >= 2 {
                return false;
            }
        } else {
            ascii_run = 0;
        }
    }
    true
}

/// Shared menu-level layout & interaction context passed from [`super::MacMenu`] into each item.
pub(super) struct MenuItemBuildCtx<'a> {
    pub option_alt_held: bool,
    pub liquid_glass: bool,
    pub flash: Option<&'a MenuConfirmFlashState>,
    pub reserve_check_column: bool,
    pub reserve_icon_column: bool,
    pub menu_key_prefix: Option<&'a str>,
    pub submenu_open: bool,
}

/// Official macOS 27 `Hover + Key` solid blue highlight (`483:7525`, `T3-P0-09`).
pub const MENU_HOVER_KEY_BLUE_HEX: u32 = 0x0069F9;

struct MenuItemAlt {
    id: String,
    label: String,
    shortcut: Option<String>,
    destructive: Option<bool>,
}

/// Interactive or fixed-position disabled row inside [`super::MacMenu`].
pub struct MacMenuItem {
    pub(super) id: String,
    label: String,
    icon: Option<&'static Icon>,
    icon_pixels: Option<Box<Pixels>>,
    pub(super) checkable: bool,
    pub(super) checked: bool,
    pub(super) mixed: bool,
    shortcut: Option<String>,
    has_submenu: bool,
    pub(super) submenu_entries: Vec<MacMenuEntry>,
    destructive: bool,
    enabled: bool,
    key_selected: bool,
    alt: Option<Box<MenuItemAlt>>,
    state: ControlState,
    on_select: Option<Box<dyn FnOnce(El) -> El>>,
    on_hover_change: Option<Box<dyn FnOnce(El) -> El>>,
}

impl MacMenuItem {
    /// Creates an enabled menu action item with `id` and display `label`.
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            icon_pixels: None,
            checkable: false,
            checked: false,
            mixed: false,
            shortcut: None,
            has_submenu: false,
            submenu_entries: Vec::new(),
            destructive: false,
            enabled: true,
            key_selected: false,
            alt: None,
            state: ControlState::Rest,
            on_select: None,
            on_hover_change: None,
        }
    }

    pub fn icon(mut self, glyph: &'static Icon) -> Self {
        self.icon = Some(glyph);
        self.icon_pixels = None;
        self
    }

    /// Attaches a full-color RGBA bitmap icon (e.g. an associated application icon in "Open With").
    pub fn icon_pixels(mut self, pixels: Pixels) -> Self {
        self.icon_pixels = Some(Box::new(pixels));
        self.icon = None;
        self
    }

    /// Marks this item as a toggleable checkmark item so the `18pt` leading checkmark column stays
    /// aligned whether checked (`✓`) or unchecked (blank).
    pub fn checkable(mut self, checkable: bool) -> Self {
        self.checkable = checkable;
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checkable = true;
        self.checked = checked;
        self
    }

    pub fn mixed(mut self, mixed: bool) -> Self {
        self.checkable = true;
        self.mixed = mixed;
        self
    }

    pub fn shortcut(mut self, shortcut: impl Into<String>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    pub fn submenu(mut self, has_submenu: bool) -> Self {
        self.has_submenu = has_submenu;
        self
    }

    /// Attaches real cascading level-2 submenu entries displayed to the right of this parent item
    /// when `MacMenu::open_submenu(Some(&self.id))` is active.
    pub fn submenu_items(mut self, entries: Vec<MacMenuEntry>) -> Self {
        self.has_submenu = true;
        self.submenu_entries = entries;
        self
    }

    pub fn destructive(mut self, destructive: bool) -> Self {
        self.destructive = destructive;
        self
    }

    /// Sets availability. Disabled items remain rendered in-place at their fixed index.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.enabled = !disabled;
        self
    }

    /// Enables the official macOS 27 `Hover + Key` solid blue highlight (`#0069F9` + white ink,
    /// `483:7525`, `T3-P0-09`) distinct from neutral parent `Hover`.
    pub fn key_selected(mut self, selected: bool) -> Self {
        self.key_selected = selected;
        self
    }

    /// Configures an `Option/Alt` alternate `(id, label)` displayed when `option_alt_held` is true.
    pub fn alt(mut self, alt_id: impl Into<String>, alt_label: impl Into<String>) -> Self {
        let entry = self.alt.get_or_insert_with(|| {
            Box::new(MenuItemAlt {
                id: String::new(),
                label: String::new(),
                shortcut: None,
                destructive: None,
            })
        });
        entry.id = alt_id.into();
        entry.label = alt_label.into();
        self
    }

    pub fn alt_shortcut(mut self, shortcut: impl Into<String>) -> Self {
        let entry = self.alt.get_or_insert_with(|| {
            Box::new(MenuItemAlt {
                id: self.id.clone(),
                label: self.label.clone(),
                shortcut: None,
                destructive: None,
            })
        });
        entry.shortcut = Some(shortcut.into());
        self
    }

    pub fn alt_destructive(mut self, destructive: bool) -> Self {
        let entry = self.alt.get_or_insert_with(|| {
            Box::new(MenuItemAlt {
                id: self.id.clone(),
                label: self.label.clone(),
                shortcut: None,
                destructive: None,
            })
        });
        entry.destructive = Some(destructive);
        self
    }

    /// Forces a deterministic visual state (`Hover`, `Pressed`, `Focus` = `Hover + Key`, `Disabled`).
    pub fn state(mut self, state: ControlState) -> Self {
        self.state = state;
        if state == ControlState::Disabled {
            self.enabled = false;
        }
        self
    }

    pub fn on_select<S: 'static>(mut self, f: impl Fn(&mut S) + 'static) -> Self {
        self.on_select = Some(Box::new(move |e| e.on_press(f)));
        self
    }

    pub fn on_select_tx<S: 'static>(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.on_select = Some(Box::new(move |e| e.on_press(f)));
        self
    }

    /// Registers a hover enter/leave handler (used to drive `140ms` cascading submenu auto-open
    /// and `180ms` Safe Triangle hover protection).
    pub fn on_hover_change<S: 'static>(mut self, f: impl Fn(&mut S, bool, &mut Tx) + 'static) -> Self {
        self.on_hover_change = Some(Box::new(move |e| e.on_hover_change(f)));
        self
    }

    #[inline]
    pub fn is_enabled(&self) -> bool {
        self.enabled && self.state != ControlState::Disabled
    }

    #[inline]
    pub fn effective_id(&self, option_alt_held: bool) -> &str {
        if option_alt_held {
            self.alt
                .as_deref()
                .map(|a| a.id.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(&self.id)
        } else {
            &self.id
        }
    }

    #[inline]
    pub fn effective_label(&self, option_alt_held: bool) -> &str {
        if option_alt_held {
            self.alt
                .as_deref()
                .map(|a| a.label.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(&self.label)
        } else {
            &self.label
        }
    }

    #[inline]
    pub fn effective_shortcut(&self, option_alt_held: bool) -> Option<&str> {
        if option_alt_held {
            self.alt
                .as_deref()
                .and_then(|a| a.shortcut.as_deref())
                .or(self.shortcut.as_deref())
        } else {
            self.shortcut.as_deref()
        }
    }

    #[inline]
    pub fn effective_destructive(&self, option_alt_held: bool) -> bool {
        if option_alt_held {
            self.alt
                .as_deref()
                .and_then(|a| a.destructive)
                .unwrap_or(self.destructive)
        } else {
            self.destructive
        }
    }

    /// Builds this menu item row for `theme`, `option_alt_held`, and optional active `flash`.
    pub fn build(
        self,
        theme: &MacTheme,
        option_alt_held: bool,
        flash: Option<&MenuConfirmFlashState>,
    ) -> El {
        let ctx = MenuItemBuildCtx {
            option_alt_held,
            liquid_glass: false,
            flash,
            reserve_check_column: self.checkable || self.checked || self.mixed,
            reserve_icon_column: false,
            menu_key_prefix: None,
            submenu_open: false,
        };
        self.build_with_gutter(theme, &ctx)
    }

    pub(super) fn build_with_gutter(self, theme: &MacTheme, ctx: &MenuItemBuildCtx<'_>) -> El {
        let option_alt_held = ctx.option_alt_held;
        let flash = ctx.flash;
        let reserve_check_column = ctx.reserve_check_column;
        let reserve_icon_column = ctx.reserve_icon_column;
        let menu_key_prefix = ctx.menu_key_prefix;
        let submenu_open = ctx.submenu_open;
        let sz = theme.control_size;
        let (row_h, menu_font_pt, gap) = if ctx.liquid_glass {
            (28.0, 13.0, 7.0)
        } else {
            (MENU_HEIGHT.for_size(sz), MENU_FONT_SIZE.for_size(sz), 4.0)
        };
        let font_style = TextStyle::new(menu_font_pt, FONT_WEIGHT_MEDIUM);
        let sym_font_sz = MENU_SYMBOL_FONT_SIZE.for_size(sz).max(menu_font_pt);
        let sym_w = MENU_SYMBOL_WIDTH.for_size(sz);

        let enabled = self.is_enabled();
        let eff_id = self.effective_id(option_alt_held).to_string();
        let eff_label = self.effective_label(option_alt_held).to_string();
        let eff_shortcut = self.effective_shortcut(option_alt_held).map(str::to_string);
        let eff_destructive = self.effective_destructive(option_alt_held);

        let flash_match = flash
            .filter(|f| f.action_id() == eff_id || f.action_id() == self.id)
            .map(MenuConfirmFlashState::phase);
        let colors = resolve_menu_item_colors(
            theme,
            self.state,
            self.key_selected,
            enabled,
            eff_destructive,
            submenu_open,
            flash_match,
        );

        let safe_key = self.id.replace('/', "_");
        let item_key = match menu_key_prefix {
            Some(prefix) => format!("{prefix}-item-{safe_key}"),
            None => format!("mac-menu-item-{safe_key}"),
        };
        let mut node = row()
            .key(item_key)
            .role("menuitem")
            .label(eff_label.clone())
            .w_full()
            .h(row_h)
            .px(MENU_ROW_PAD_X_DIP)
            .gap(gap)
            .center_y()
            .radius(MENU_ITEM_RADIUS_DIP)
            .continuous_corners()
            .fill(colors.static_fill)
            .disabled(!enabled);

        if let Some(sc) = &eff_shortcut {
            node = node.shortcut_hint(sc.clone());
        }
        if self.mixed {
            node = node.checked_mixed();
        } else if self.checked {
            node = node.checked(true);
        }
        if self.has_submenu {
            node = node.expanded(submenu_open);
        }

        let use_live_accent_hover = enabled
            && flash.is_none()
            && self.state == ControlState::Rest
            && !self.key_selected;

        if enabled && flash.is_none() {
            let hover_fill = if use_live_accent_hover {
                colors.key_highlight_fill
            } else {
                colors.neutral_hover_fill
            };
            node = node.hover(hover_fill).press(colors.press_fill).hit();
            if use_live_accent_hover {
                node = node
                    .hover_group()
                    .hover_motion(Anim::INSTANT, Anim::INSTANT);
            }
            if let Some(on_select) = self.on_select {
                node = on_select(node);
            }
            if let Some(on_hover) = self.on_hover_change {
                node = on_hover(node);
            }
        }

        let font_for_label = if eff_destructive && enabled && !ctx.liquid_glass {
            TextStyle::new(font_style.size, 550.0)
        } else {
            font_style
        };

        let cell_cfg = MenuRowCellCfg {
            safe_key: &safe_key,
            row_h,
            sym_w,
            sym_font_sz,
            menu_font_pt,
            font_for_label,
            reserve_check_column,
            reserve_icon_column,
            mixed: self.mixed,
            checked: self.checked,
            icon: self.icon,
            icon_pixels: self.icon_pixels.as_deref(),
            eff_label: &eff_label,
            eff_shortcut: eff_shortcut.as_deref(),
            has_submenu: self.has_submenu,
        };

        if use_live_accent_hover {
            let rest_layer = row()
                .w_full()
                .h(row_h)
                .gap(gap)
                .center_y()
                .group_opacity(1.0, 0.0)
                .transition(Transition::none())
                .motion(Spring::NONE)
                .children(build_menu_row_cells(
                    &cell_cfg,
                    colors.ink,
                    colors.shortcut_ink,
                    true,
                ));
            let hover_layer = row()
                .pin(
                    Some(MENU_ROW_PAD_X_DIP),
                    Some(0.0),
                    Some(MENU_ROW_PAD_X_DIP),
                    Some(0.0),
                )
                .gap(gap)
                .center_y()
                .group_opacity(0.0, 1.0)
                .transition(Transition::none())
                .motion(Spring::NONE)
                .a11y_hidden()
                .children(build_menu_row_cells(
                    &cell_cfg,
                    colors.active_ink,
                    colors.active_shortcut_ink,
                    false,
                ));
            node = node.child(rest_layer).child(hover_layer);
        } else {
            node = node.children(build_menu_row_cells(
                &cell_cfg,
                colors.ink,
                colors.shortcut_ink,
                true,
            ));
        }

        node
    }
}

struct MenuRowCellCfg<'a> {
    safe_key: &'a str,
    row_h: f32,
    sym_w: f32,
    sym_font_sz: f32,
    menu_font_pt: f32,
    font_for_label: TextStyle,
    reserve_check_column: bool,
    reserve_icon_column: bool,
    mixed: bool,
    checked: bool,
    icon: Option<&'static Icon>,
    icon_pixels: Option<&'a Pixels>,
    eff_label: &'a str,
    eff_shortcut: Option<&'a str>,
    has_submenu: bool,
}

/// Builds decoupled leading checkmark column (`U+100185`), inline item icon (`U+100241`),
/// label, `12×16` shortcut grid, and `12×row_h` submenu chevron (`121:12600`, `T3-P0-10`).
fn build_menu_row_cells(
    cfg: &MenuRowCellCfg<'_>,
    fg_ink: Color,
    sc_ink: Color,
    with_keys: bool,
) -> Vec<El> {
    let mut cells = Vec::with_capacity(5);
    if cfg.reserve_check_column {
        cells.push(build_menu_check_slot(
            cfg.safe_key,
            cfg.row_h,
            cfg.mixed,
            cfg.checked,
            fg_ink,
            with_keys,
        ));
    }
    if let Some(px) = cfg.icon_pixels {
        let icon_dim = cfg.sym_font_sz.clamp(15.0, 18.0);
        let mut inline_icon = el()
            .size(cfg.sym_w.max(icon_dim), cfg.row_h)
            .center()
            .child(
                el().size(icon_dim, icon_dim)
                    .radius(3.5)
                    .clip_rounded(3.5)
                    .pixels_fit(px, SurfaceFit::Fit),
            )
            .a11y_hidden();
        if with_keys {
            inline_icon = inline_icon.key(format!("mac-menu-item-icon-{}", cfg.safe_key));
        }
        cells.push(inline_icon);
    } else if let Some(glyph) = cfg.icon {
        let mut inline_icon = el()
            .size(cfg.sym_w.max(cfg.sym_font_sz), cfg.row_h)
            .center()
            .child(icon(glyph, cfg.sym_font_sz).color(fg_ink))
            .a11y_hidden();
        if with_keys {
            inline_icon = inline_icon.key(format!("mac-menu-item-icon-{}", cfg.safe_key));
        }
        cells.push(inline_icon);
    } else if cfg.reserve_icon_column {
        let mut icon_gutter = el()
            .size(cfg.sym_w.max(cfg.sym_font_sz), cfg.row_h)
            .a11y_hidden();
        if with_keys {
            icon_gutter = icon_gutter.key(format!("mac-menu-item-icon-{}", cfg.safe_key));
        }
        cells.push(icon_gutter);
    }
    cells.push(
        text(cfg.eff_label.to_string())
            .font(cfg.font_for_label)
            .color(fg_ink)
            .truncate()
            .shrink(),
    );
    cells.push(spacer());
    if let Some(sc) = cfg.eff_shortcut {
        cells.push(build_shortcut_keycap_grid(
            cfg.safe_key,
            sc,
            cfg.menu_font_pt,
            sc_ink,
            with_keys,
        ));
    }
    if cfg.has_submenu {
        let mut sub_el = el()
            .size(12.0, cfg.row_h)
            .center()
            .child(icon(&MacIcon::CHEVRON_RIGHT, cfg.menu_font_pt).color(fg_ink))
            .a11y_hidden();
        if with_keys {
            sub_el = sub_el.key(format!("mac-menu-item-submenu-{}", cfg.safe_key));
        }
        cells.push(sub_el);
    }
    cells
}

struct MenuItemVisualColors {
    static_fill: Color,
    key_highlight_fill: Color,
    neutral_hover_fill: Color,
    press_fill: Color,
    ink: Color,
    shortcut_ink: Color,
    active_ink: Color,
    active_shortcut_ink: Color,
}

fn resolve_menu_item_colors(
    theme: &MacTheme,
    state: ControlState,
    key_selected: bool,
    enabled: bool,
    eff_destructive: bool,
    submenu_open: bool,
    flash_match: Option<MenuConfirmFlashPhase>,
) -> MenuItemVisualColors {
    let palette = theme.palette();

    // Dual hover states (`T3-P0-09`):
    // - `Hover` (`submenu_open` parent): translucent neutral pill + primary text.
    // - `Hover + Key` / live pointer hover (`483:7525`): solid system `MacAccent`
    //   (`#0069F9` for default Blue) + crisp inverted foreground (dark charcoal on Yellow).
    let key_highlight_fill = if theme.accent == MacAccent::Blue && !theme.high_contrast {
        srgb_hex(MENU_HOVER_KEY_BLUE_HEX, 1.0)
    } else {
        theme.accent_color()
    };
    let neutral_hover_fill = if theme.high_contrast {
        theme.accent_color()
    } else if theme.dark {
        Color::WHITE.alpha(0.14)
    } else {
        srgb_rgba(0, 0, 0, 0.10)
    };
    let press_fill = if theme.high_contrast {
        theme.accent_vibrant()
    } else {
        key_highlight_fill
    };

    let is_hover_key = enabled
        && (key_selected
            || state == ControlState::Focus
            || state == ControlState::Pressed
            || matches!(
                flash_match,
                Some(MenuConfirmFlashPhase::On | MenuConfirmFlashPhase::FadeOut)
            ));
    let is_neutral_hover =
        enabled && !is_hover_key && (state == ControlState::Hover || submenu_open);

    let static_fill = match flash_match {
        Some(MenuConfirmFlashPhase::Off) => Color::TRANSPARENT,
        Some(MenuConfirmFlashPhase::On | MenuConfirmFlashPhase::FadeOut) => key_highlight_fill,
        None if state == ControlState::Pressed && enabled => press_fill,
        None if is_hover_key => key_highlight_fill,
        None if is_neutral_hover => neutral_hover_fill,
        None => Color::TRANSPARENT,
    };

    let active_ink = if theme.accent == MacAccent::Yellow {
        srgb_rgba(20, 20, 22, 0.96)
    } else {
        Color::WHITE
    };
    let active_shortcut_ink = if theme.accent == MacAccent::Yellow {
        srgb_rgba(20, 20, 22, 0.72)
    } else {
        Color::WHITE.alpha(0.92)
    };

    let inverted_on_accent = is_hover_key || (theme.high_contrast && is_neutral_hover);
    let red_ink = MacAccent::Red.color(theme.dark, theme.high_contrast);
    let ink = if !enabled {
        palette.label_tertiary
    } else if inverted_on_accent {
        active_ink
    } else if eff_destructive {
        red_ink
    } else {
        palette.label_primary
    };

    let shortcut_ink = if !enabled {
        palette.label_tertiary
    } else if inverted_on_accent {
        active_shortcut_ink
    } else {
        palette.label_secondary
    };

    MenuItemVisualColors {
        static_fill,
        key_highlight_fill,
        neutral_hover_fill,
        press_fill,
        ink,
        shortcut_ink,
        active_ink,
        active_shortcut_ink,
    }
}

fn build_menu_check_slot(
    safe_key: &str,
    row_h: f32,
    mixed: bool,
    checked: bool,
    ink: Color,
    with_key: bool,
) -> El {
    let check_glyph = if mixed {
        Some(icon(&MacIcon::MINUS, 9.0).color(ink))
    } else if checked {
        Some(icon(&MacIcon::CHECKMARK, 10.0).color(ink))
    } else {
        None
    };
    let mut slot = el()
        .size(MENU_CHECK_COLUMN_W_DIP, row_h)
        .center()
        .children(check_glyph)
        .a11y_hidden();
    if with_key {
        slot = slot.key(format!("mac-menu-item-check-{safe_key}"));
    }
    slot
}

fn build_shortcut_keycap_grid(
    safe_key: &str,
    sc: &str,
    menu_font_pt: f32,
    shortcut_ink: Color,
    with_key: bool,
) -> El {
    if !is_macos_symbol_keycap_shortcut(sc) {
        // Windows-style word/chord shortcuts (`Ctrl+C`, `Ctrl+Shift+Z`, `Space`, `F2`, `Del`):
        // render as compact single-line tabular text instead of spaced `12×16` per-char cells.
        let compact_style = TextStyle::new((menu_font_pt - 1.0).max(11.0), 450.0).tabular_nums();
        let mut compact_row = row()
            .h(MENU_SHORTCUT_CELL_H_DIP)
            .center_y()
            .a11y_hidden()
            .max_w(116.0)
            .child(text(sc.to_string()).font(compact_style).color(shortcut_ink).truncate());
        if with_key {
            compact_row = compact_row.key(format!("mac-menu-item-shortcut-{safe_key}"));
        }
        return compact_row;
    }

    // Official `_Shortcuts` (`483:7601`, `T3-P1-14`): fixed `12×16` per-keycap grid (`gap=1.0`),
    // `Menu/Font Size` (`10/11/13pt`) `SF Pro Medium (510)`.
    let sc_style = TextStyle::new(menu_font_pt, FONT_WEIGHT_MEDIUM);
    let mut keycap_grid = row()
        .gap(MENU_SHORTCUT_CELL_GAP_DIP)
        .center_y()
        .a11y_hidden();
    if with_key {
        keycap_grid = keycap_grid.key(format!("mac-menu-item-shortcut-{safe_key}"));
    }
    for ch in sc.chars() {
        keycap_grid = keycap_grid.child(
            el().size(MENU_SHORTCUT_CELL_W_DIP, MENU_SHORTCUT_CELL_H_DIP)
                .center()
                .child(text(ch.to_string()).font(sc_style).color(shortcut_ink)),
        );
    }
    keycap_grid
}
