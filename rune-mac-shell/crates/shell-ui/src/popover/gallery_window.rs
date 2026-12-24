//! Independent widget library. Only Save hands the edited order and card styles to the shell.
pub use super::gallery_island_preview::gallery_poll;
use super::{
    gallery_island::{GalleryIslandState, render_gallery_island_pane},
    gallery_window_nav::{configure_gallery_help_look, gallery_navigation, gallery_preview_stage_shell},
    gallery_workshop::{WorkshopState, render_workshop_pane},
    widget_gallery::localized_size_label,
    widget_gallery_grid::render_widget_preview_card_styled,
};
use crate::{
    UiLocale,
    colors::{fg_primary, fg_secondary, popover_card_border},
    dock::DEFAULT_DOCK_BLUR_PERCENT,
    settings_window::{Label, window_frame_with_controls},
    widget_renderer::WidgetGalleryTemplate,
    win_controls::{
        WIN_CTRL_GROUP_W_DIP, WinControlsStyle, build_caption_controls, pin_top_right_controls,
    },
};
use macos_kit::{
    MacTheme, VirtualViewportSpec,
    chrome::{MacToolbar, MacWindowChrome, WindowChromeConfig},
    compute_virtual_slice,
    controls::MacSegmentedControl,
    icons::MacIcon,
    tokens::{
        sizes::ControlSize,
        typography::{MacTextRole, MacTypography},
    },
};
use rune::{
    Color, Cx, Drag, El, Live, Phase, ScrollFade, ScrollPos, ScrollSpec, TextStyle, Tx, col, el,
    icon, row, spacer, text,
};
use shell_widget_ir::{WidgetCardStyle, WidgetCategory, WidgetSize, WidgetTree};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
};

const LIBRARY_CARD_H: f32 = 176.;
const LIBRARY_ROW_STRIDE: f32 = LIBRARY_CARD_H + GAP;

pub const SIZE: (f32, f32) = (1040., 658.);
pub(super) const SIDEBAR_W: f32 = 204.;
pub(super) const PREVIEW_W: f32 = 388.;
const DIVIDER: f32 = SIZE.0 - PREVIEW_W;
const GAP: f32 = 12.;
pub(super) const SIDEBAR_TOP_INSET: f32 = 16.;

const ALL_CATEGORIES: [WidgetCategory; 8] = [
    WidgetCategory::Clock,
    WidgetCategory::Weather,
    WidgetCategory::Productivity,
    WidgetCategory::System,
    WidgetCategory::Media,
    WidgetCategory::Finance,
    WidgetCategory::Photos,
    WidgetCategory::Utilities,
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub existing: Option<u64>,
    pub widget: String,
    pub size: WidgetSize,
    pub name: String,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Draft {
    pub desktop: Vec<Item>,
    pub accessories: Vec<Item>,
    pub desktop_style: WidgetCardStyle,
    pub nc_style: WidgetCardStyle,
}

pub type Save = Arc<dyn Fn(&Draft) -> Result<(), String> + Send + Sync>;

pub struct Gallery {
    pub locale: UiLocale,
    pub dark: bool,
    pub reduced: bool,
    pub tiled_sidebar: bool,
    pub blur_percent: u32,
    pub glass_tinted: bool,
    pub frosted: bool,
    pub templates: Vec<WidgetGalleryTemplate>,
    pub trees: BTreeMap<(String, WidgetSize), WidgetTree>,
    pub live_trees: BTreeMap<(bool, u64), WidgetTree>,
    pub draft: Draft,
    pub notices: Vec<(String, String)>,
    pub save: Option<Save>,
    pub notifications: bool,
    pub category: Option<WidgetCategory>,
    pub desktop_expanded: bool,
    pub nc_expanded: bool,
    pub error: Option<String>,
    pub dragging: Option<(Item, Option<usize>, [f32; 2])>,
    /// GPU-live drag ghost offset `[x, y]` updated via `tx.live_only()` so dragging does not
    /// rebuild the entire preview grid on every mouse pixel.
    #[doc(hidden)]
    pub drag_offset: Live<[f32; 2]>,
    #[doc(hidden)]
    pub library_scroll_y_bits: Arc<AtomicU32>,
    #[doc(hidden)]
    pub library_visible_rows: (usize, usize),
    pub positions: Vec<[f32; 4]>,
    pub query: rune::TextEdit,
    pub island_only: bool,
    pub island_studio: GalleryIslandState,
    pub workshop: WorkshopState,
}

impl Default for Gallery {
    fn default() -> Self {
        Self {
            locale: UiLocale::default(),
            dark: false,
            reduced: false,
            tiled_sidebar: false,
            blur_percent: DEFAULT_DOCK_BLUR_PERCENT,
            glass_tinted: true,
            frosted: false,
            templates: Vec::new(),
            trees: BTreeMap::new(),
            live_trees: BTreeMap::new(),
            draft: Draft::default(),
            notices: Vec::new(),
            save: None,
            notifications: false,
            category: None,
            desktop_expanded: true,
            nc_expanded: true,
            error: None,
            dragging: None,
            drag_offset: Live::new([0.0, 0.0]),
            library_scroll_y_bits: Arc::new(AtomicU32::new(0)),
            library_visible_rows: (0, 12),
            positions: Vec::new(),
            query: rune::TextEdit::default(),
            island_only: false,
            island_studio: GalleryIslandState::default(),
            workshop: WorkshopState::default(),
        }
    }
}

impl Gallery {
    pub fn select(&mut self, nc: bool, category: Option<WidgetCategory>) {
        self.island_studio.active = false;
        self.workshop.active = false;
        self.notifications = nc;
        self.category = category;
        self.query = Default::default();
        self.dragging = None;
        self.library_scroll_y_bits
            .store(0.0f32.to_bits(), Ordering::Relaxed);
        self.library_visible_rows = (0, 12);
        self.positions.clear();
        self.error = None;
        self.bound_preview_caches();
    }

    pub fn active_card_style(&self) -> WidgetCardStyle {
        if self.notifications {
            self.draft.nc_style
        } else {
            self.draft.desktop_style
        }
    }

    pub fn set_active_card_style(&mut self, style: WidgetCardStyle) {
        self.error = None;
        if self.notifications {
            self.draft.nc_style = style;
        } else {
            self.draft.desktop_style = style;
        }
    }

    fn items(&self) -> &[Item] {
        if self.notifications {
            &self.draft.accessories
        } else {
            &self.draft.desktop
        }
    }

    fn edit(&mut self) -> &mut Vec<Item> {
        self.error = None;
        if self.notifications {
            &mut self.draft.accessories
        } else {
            &mut self.draft.desktop
        }
    }

    fn insert(&mut self, item: Item, at: usize) {
        if item.size.is_island() || item.size.is_accessory() != self.notifications {
            return;
        }
        let items = self.edit();
        items.insert(at.min(items.len()), item);
    }

    fn message(&self, cn: &'static str, en: &'static str) -> &'static str {
        if self.locale.is_chinese() { cn } else { en }
    }

    pub(super) fn desktop_label(&self) -> &'static str {
        match self.locale {
            UiLocale::ZhCn => "桌面组件",
            UiLocale::ZhTw | UiLocale::ZhHk => "桌面小工具",
            UiLocale::EnUs => "Desktop Widgets",
        }
    }

    #[inline]
    pub fn surface_style(&self) -> crate::surface_material::GlobalSurfaceStyle {
        crate::surface_material::GlobalSurfaceStyle::from_flags(
            self.frosted,
            self.glass_tinted,
            self.blur_percent,
        )
    }

    fn style_segment_labels(&self) -> [&'static str; 2] {
        if self.frosted {
            match self.locale {
                UiLocale::ZhCn => ["毛玻璃", "原始卡片"],
                UiLocale::ZhTw => ["霧面玻璃", "原始卡片"],
                UiLocale::ZhHk => ["磨砂玻璃", "原始卡片"],
                UiLocale::EnUs => ["Frosted", "Original"],
            }
        } else {
            match self.locale {
                UiLocale::ZhCn => ["液态玻璃", "原始卡片"],
                UiLocale::ZhTw | UiLocale::ZhHk => ["液態玻璃", "原始卡片"],
                UiLocale::EnUs => ["Liquid Glass", "Original"],
            }
        }
    }

    pub(super) fn category_name(&self, category: WidgetCategory) -> &'static str {
        let strings = self.locale.strings();
        match category {
            WidgetCategory::Clock => strings.widget_cat_clock,
            WidgetCategory::Weather => strings.widget_cat_weather,
            WidgetCategory::Productivity => strings.widget_cat_productivity,
            WidgetCategory::System => strings.widget_cat_system,
            WidgetCategory::Media => strings.widget_cat_media,
            WidgetCategory::Finance => strings.widget_cat_finance,
            WidgetCategory::Photos => strings.widget_cat_photos,
            WidgetCategory::Utilities => strings.widget_cat_utilities,
        }
    }

    pub(super) fn categories_for(&self, nc: bool) -> Vec<WidgetCategory> {
        ALL_CATEGORIES
            .iter()
            .copied()
            .filter(|&category| {
                self.templates.iter().any(|t| {
                    t.category == category
                        && t.supported_sizes
                            .iter()
                            .any(|sz| !sz.is_island() && sz.is_accessory() == nc)
                })
            })
            .collect()
    }

    fn drop_index(&self, point: [f32; 2]) -> usize {
        self.positions
            .iter()
            .take(self.items().len())
            .position(|[x, y, w, h]| point[1] < *y || (point[1] < y + h && point[0] < x + w / 2.))
            .unwrap_or(self.items().len())
    }

    fn preview_drop_slot(&self, point: [f32; 2], divider_x: f32, win_size: (f32, f32)) -> Option<usize> {
        if point[0] >= divider_x && (SIDEBAR_TOP_INSET..win_size.1 - 50.).contains(&point[1]) {
            Some(self.drop_index(point))
        } else {
            None
        }
    }

    fn drag(
        &mut self,
        d: &Drag,
        item: &Item,
        from: Option<usize>,
        divider_x: f32,
        win_size: (f32, f32),
        tx: &mut Tx,
    ) {
        let point = d.window_point();
        if d.cancelled() {
            if self.dragging.take().is_none() {
                tx.live_only();
            }
            return;
        }
        if d.phase == Phase::Move {
            if d.dx.hypot(d.dy) <= 5. {
                tx.live_only();
                return;
            }
            self.drag_offset.snap([point[0] - 57., point[1] - 40.]);
            let prev_slot = self.dragging.as_ref().and_then(|(_, prev_from, prev_pt)| {
                prev_from
                    .is_none()
                    .then(|| self.preview_drop_slot(*prev_pt, divider_x, win_size))
                    .flatten()
            });
            let next_slot = if from.is_none() {
                self.preview_drop_slot(point, divider_x, win_size)
            } else {
                None
            };
            let was_dragging = self.dragging.is_some();
            if let Some(active) = &mut self.dragging {
                active.2 = point;
            } else {
                self.dragging = Some((item.clone(), from, point));
            }
            if was_dragging && prev_slot == next_slot {
                tx.live_only();
            }
            return;
        }
        if d.phase != Phase::Up {
            tx.live_only();
            return;
        }
        if self.dragging.take().is_none() {
            tx.live_only();
            return;
        }
        if !(SIDEBAR_W..win_size.0).contains(&point[0])
            || !(SIDEBAR_TOP_INSET..win_size.1 - 50.).contains(&point[1])
        {
            return;
        }
        let mut index = self.drop_index(point);
        if let Some(i) = from {
            if i >= self.items().len() {
                return;
            }
            self.edit().remove(i);
            if i < index {
                index -= 1;
            }
        }
        if point[0] >= divider_x {
            self.insert(item.clone(), index);
        }
    }

    fn face(&self, item: &Item, key: &str, id: u64, width: f32, height: f32) -> El {
        let (w, h) = item.size.dimensions_dip();
        let scale = (width / w).min(height / h).min(1.);
        let tree = item
            .existing
            .and_then(|id| self.live_trees.get(&(self.notifications, id)))
            .or_else(|| self.trees.get(&(item.widget.clone(), item.size)));
        let muted = fg_secondary(self.dark);
        let face = render_widget_preview_card_styled(
            &Default::default(),
            key,
            id,
            item.size,
            w * scale,
            h * scale,
            scale,
            tree,
            &item.name,
            &item.widget,
            self.active_card_style(),
            self.surface_style(),
            self.locale,
            self.dark,
            self.reduced,
            popover_card_border(self.dark),
            fg_primary(self.dark),
            muted,
            muted,
            false,
        );
        el().size(width, height).center().child(face).inert()
    }

    fn library_card(
        &self,
        entry: (Item, bool),
        index: usize,
        card_w: f32,
        divider_x: f32,
        win_size: (f32, f32),
        theme: &MacTheme,
    ) -> El {
        let (item, island_ready) = entry;
        let key = format!("library-{index}");
        let plus = item.clone();
        let accent = theme.accent_color();
        let name = item.name.clone();
        let size = localized_size_label(self.locale, item.size);
        let stage_w = (card_w - 20.).max(120.);
        let stage_h = 116.;
        let stage = el()
            .size(stage_w, stage_h)
            .radius(12.)
            .continuous_corners()
            .clip_rounded(12.)
            .fill(fg_primary(self.dark).alpha(if self.dark { 0.03 } else { 0.025 }))
            .hit()
            .on_drag(move |s: &mut Self, d, tx| s.drag(d, &item, None, divider_x, win_size, tx))
            .child(self.face(&plus, &key, index as u64 + 1000, stage_w, stage_h));

        let mut footer = row()
            .w_full()
            .center_y()
            .gap(6.)
            .child(
                text(name)
                    .font(TextStyle::new(13., 560.))
                    .truncate()
                    .color(fg_primary(self.dark)),
            )
            .child(
                text(size)
                    .font(TextStyle::new(11., 460.))
                    .color(fg_secondary(self.dark)),
            );
        if island_ready {
            footer = footer.child(
                row()
                    .h(18.)
                    .px(6.)
                    .gap(3.)
                    .center()
                    .radius(9.)
                    .fill(accent.alpha(0.14))
                    .child(icon(&MacIcon::ISLAND_PILL, 10.).color(accent))
                    .child(
                        text(self.locale.strings().gallery_island_badge)
                            .font(TextStyle::new(10., 600.))
                            .color(accent),
                    ),
            );
        }
        let footer = footer.child(spacer()).child(
            el().key(format!("add-{index}"))
                .size(26., 26.)
                .radius(13.)
                .center()
                .role("button")
                .label(self.locale.strings().widget_gallery_add)
                .fill(accent.alpha(0.14))
                .hover(accent.alpha(0.25))
                .on_press(move |s: &mut Self| s.insert(plus.clone(), s.items().len()))
                .child(icon(&MacIcon::PLUS, 13.).color(accent)),
        );

        col()
            .key(key)
            .w(card_w)
            .h(176.)
            .padding(10.)
            .gap(8.)
            .radius(15.)
            .continuous_corners()
            .fill(fg_primary(self.dark).alpha(0.045))
            .hover(fg_primary(self.dark).alpha(0.08))
            .hit()
            .child(stage)
            .child(footer)
    }

    fn island_filter_chip(&self, theme: &MacTheme) -> El {
        let label = self.locale.strings().gallery_filter_island;
        let active = self.island_only;
        let accent = theme.accent_color();
        let fg = fg_primary(self.dark);
        let (bg, hover_bg, ink) = if active {
            (accent, accent.alpha(0.86), Color::WHITE)
        } else {
            (fg.alpha(0.07), fg.alpha(0.14), fg)
        };
        row()
            .key("gallery-filter-island")
            .h(34.)
            .px(11.)
            .gap(5.)
            .center()
            .radius(11.)
            .role("button")
            .label(label)
            .fill(bg)
            .hover(hover_bg)
            .hit()
            .on_press(|s: &mut Self| {
                s.island_only = !s.island_only;
                s.library_scroll_y_bits
                    .store(0.0f32.to_bits(), Ordering::Relaxed);
                s.library_visible_rows = (0, 12);
            })
            .child(icon(&MacIcon::ISLAND_PILL, 13.).color(ink))
            .child(text(label).font(TextStyle::new(12., 580.)).color(ink))
    }

    fn library(
        &self,
        lib_w: f32,
        body_h: f32,
        divider_x: f32,
        win_size: (f32, f32),
        theme: &MacTheme,
    ) -> El {
        let query = self.query.text.trim().to_lowercase();
        let strings = self.locale.strings();
        let mut options = Vec::new();
        for template in &self.templates {
            let island_ready = template.supported_sizes.iter().any(|s| s.is_island());
            if (self.island_only && !island_ready)
                || self.category.is_some_and(|cat| cat != template.category)
                || !(template.display_name.to_lowercase().contains(&query)
                    || template.widget_id.contains(&query)
                    || template.description.to_lowercase().contains(&query))
            {
                continue;
            }
            for &size in &template.supported_sizes {
                if !size.is_island() && size.is_accessory() == self.notifications {
                    options.push((
                        Item {
                            widget: template.widget_id.clone(),
                            name: template.display_name.clone(),
                            size,
                            existing: None,
                        },
                        island_ready,
                    ));
                }
            }
        }
        let card_w = ((lib_w - 36. - GAP) * 0.5).floor().max(150.);
        let total_rows = options.len().div_ceil(2);
        let scroll_y = f32::from_bits(self.library_scroll_y_bits.load(Ordering::Relaxed)).max(0.0);
        let grid_viewport_h = (body_h - 62.).max(LIBRARY_ROW_STRIDE);
        const GALLERY_PRELOAD_OVERSCAN_ROWS: usize = 10;
        let slice = compute_virtual_slice(
            VirtualViewportSpec::new(total_rows, LIBRARY_ROW_STRIDE, scroll_y, grid_viewport_h)
                .with_overscan(GALLERY_PRELOAD_OVERSCAN_ROWS),
        );
        // Keep bottom padding inside the measured scroll content so the final row never clips.
        let mut grid_inner = col().w_full().gap(GAP).pb(20.);
        if slice.start > 0 {
            let top_h = (slice.top_spacer_height - GAP).max(0.0);
            if top_h > 0.0 {
                grid_inner = grid_inner.child(el().key("gallery-lib-vtop").w_full().h(top_h).a11y_hidden());
            }
        }
        for row_idx in slice.range() {
            let start_item = row_idx * 2;
            let end_item = (start_item + 2).min(options.len());
            let mut line = row().w_full().gap(GAP);
            for (j, (item, island_ready)) in options[start_item..end_item].iter().enumerate() {
                line = line.child(self.library_card(
                    (item.clone(), *island_ready),
                    start_item + j,
                    card_w,
                    divider_x,
                    win_size,
                    theme,
                ));
            }
            grid_inner = grid_inner.child(line);
        }
        if slice.end < total_rows {
            let bot_h = (slice.bottom_spacer_height - GAP).max(0.0);
            if bot_h > 0.0 {
                grid_inner = grid_inner.child(el().key("gallery-lib-vbot").w_full().h(bot_h).a11y_hidden());
            }
        }
        if options.is_empty() {
            grid_inner = grid_inner.child(
                col()
                    .w_full()
                    .h(180.)
                    .center()
                    .child(text(strings.widget_gallery_empty).color(fg_secondary(self.dark))),
            );
        }
        let scroll_bits_write = self.library_scroll_y_bits.clone();
        let rendered_rows = (slice.start, slice.end);
        let island_suffix = if self.island_only { "-island" } else { "" };
        let grid_scroll = col()
            .key(format!(
                "gallery-grid-{:?}-{}-{}{}",
                self.category, self.notifications, query, island_suffix
            ))
            .w_full()
            .grow(1.)
            .min_h(0.)
            .scroll(ScrollSpec::default())
            .scroll_fade(ScrollFade::feather(14.))
            .on_scroll_offset(move |pos: ScrollPos| {
                scroll_bits_write.store(pos.offset[1].max(0.0).to_bits(), Ordering::Relaxed);
            })
            .child(grid_inner.on_layout_tx(move |st: &mut Self, _rect, tx: &mut Tx| {
                let cur_y = f32::from_bits(st.library_scroll_y_bits.load(Ordering::Relaxed)).max(0.0);
                let next = compute_virtual_slice(
                    VirtualViewportSpec::new(total_rows, LIBRARY_ROW_STRIDE, cur_y, grid_viewport_h)
                        .with_overscan(GALLERY_PRELOAD_OVERSCAN_ROWS),
                );
                let next_win = (next.start, next.end);
                if next_win != rendered_rows {
                    st.library_visible_rows = next_win;
                } else {
                    tx.live_only();
                }
            }));
        let search = row()
            .grow(1.)
            .min_w(0.)
            .h(34.)
            .gap(8.)
            .px(12.)
            .center_y()
            .radius(11.)
            .fill(fg_primary(self.dark).alpha(0.07))
            .child(icon(&MacIcon::SEARCH, 15.).color(fg_secondary(self.dark)))
            .child(
                rune::text_input(&self.query, TextStyle::new(13., 440.))
                    .key("library-query")
                    .single_line()
                    .grow(1.)
                    .label(strings.widget_gallery_search)
                    .color(fg_primary(self.dark))
                    .placeholder(strings.widget_gallery_search, fg_secondary(self.dark))
                    .on_edit(|s: &mut Self| &mut s.query),
            );
        let top_bar = row()
            .w_full()
            .center_y()
            .gap(8.)
            .child(search)
            .child(self.island_filter_chip(theme));
        col()
            .key("gallery-library-pane")
            .w(lib_w)
            .h(body_h)
            .min_h(0.)
            .px(18.)
            .pt(14.)
            .gap(14.)
            .child(top_bar)
            .child(grid_scroll)
    }

    fn placed(
        &self,
        item: &Item,
        index: usize,
        divider_x: f32,
        win_size: (f32, f32),
        theme: &MacTheme,
    ) -> El {
        let key = format!("placed-{index}");
        let value = item.clone();
        let size = if self.notifications { 92. } else { 130. };
        let remove = el()
            .key(format!("remove-{index}"))
            .size(23., 23.)
            .absolute(137., 0.)
            .radius(12.)
            .center()
            .role("button")
            .label(Label::Remove.text(self.locale))
            .fill(theme.window_bg())
            .border(1., popover_card_border(self.dark))
            .hover(theme.accent_color().alpha(0.18))
            .on_press(move |s: &mut Self| {
                if index < s.items().len() {
                    s.edit().remove(index);
                }
            })
            .child(icon(&MacIcon::XMARK, 10.).color(fg_primary(self.dark)));
        let card = col()
            .key(key.clone())
            .w(162.)
            .h(size + 32.)
            .radius(14.)
            .gap(5.)
            .center()
            .pt(3.)
            .on_layout_tx(move |s: &mut Self, rect, tx| {
                if s.dragging.is_some() {
                    tx.live_only();
                    return;
                }
                if index >= s.positions.len() {
                    s.positions.resize(index + 1, [0.; 4]);
                }
                s.positions[index] = rect;
                tx.live_only();
            });

        card.child(
            el().size(156., size)
                .hit()
                .on_drag(move |s: &mut Self, d, tx| s.drag(d, &value, Some(index), divider_x, win_size, tx))
                .child(self.face(item, &key, index as u64 + 2000, 156., size)),
        )
        .child(
            text(item.name.clone())
                .font(TextStyle::new(12., 490.))
                .color(fg_primary(self.dark))
                .truncate(),
        )
        .child(remove)
    }

    fn preview(
        &self,
        preview_w: f32,
        body_h: f32,
        divider_x: f32,
        win_size: (f32, f32),
        theme: &MacTheme,
    ) -> El {
        let fg = fg_primary(self.dark);
        let secondary = fg_secondary(self.dark);
        let title = if self.notifications {
            self.message("通知中心预览", "Notifications")
        } else {
            self.message("桌面预览", "Desktop")
        };
        let style_labels = self.style_segment_labels();
        let selected_style = usize::from(self.active_card_style().is_original_card());
        let style_segment = MacSegmentedControl::new(&style_labels, Some(selected_style))
            .key("gallery-style-segment")
            .label(self.message("小组件卡片样式", "Widget card style"))
            .size(ControlSize::Small)
            .on_select(|s: &mut Self, idx| {
                let next = if idx == 0 {
                    WidgetCardStyle::LiquidGlass
                } else {
                    WidgetCardStyle::OriginalCard
                };
                s.set_active_card_style(next);
            })
            .build(theme);

        // Keep bottom padding inside the measured scroll content so the final preview row never clips.
        let mut area_inner = col().w_full().gap(14.).pb(20.);
        let mut slots: Vec<_> = (0..self.items().len()).map(Some).collect();
        if let Some((_, None, point)) = &self.dragging
            && point[0] >= divider_x
            && (SIDEBAR_TOP_INSET..win_size.1 - 50.).contains(&point[1])
        {
            slots.insert(self.drop_index(*point), None);
        }
        for pair in slots.chunks(2) {
            let mut line = row().gap(12.).w_full();
            for slot in pair {
                line = line.child(match slot {
                    Some(i) => self.placed(&self.items()[*i], *i, divider_x, win_size, theme),
                    None => el()
                        .key("library-drop-space")
                        .size(162., if self.notifications { 124. } else { 162. })
                        .radius(14.)
                        .fill(theme.accent_color().alpha(0.08))
                        .border(1.5, theme.accent_color())
                        .center()
                        .child(icon(&MacIcon::PLUS, 22.).color(theme.accent_color())),
                });
            }
            area_inner = area_inner.child(line);
        }
        if slots.is_empty() {
            area_inner = area_inner.child(
                col()
                    .w_full()
                    .h(132.)
                    .radius(16.)
                    .border(1., secondary.alpha(0.25))
                    .center()
                    .child(
                        text(self.message("点击 + 或拖入小组件", "Click + or drag a widget here"))
                            .color(secondary),
                    ),
            );
        }
        if self.notifications {
            for (i, (name, title)) in self.notices.iter().enumerate() {
                area_inner = area_inner.child(
                    col()
                        .key(format!("preview-notice-{i}"))
                        .w_full()
                        .gap(5.)
                        .padding(14.)
                        .radius(15.)
                        .fill(theme.window_bg().alpha(0.72))
                        .child(
                            text(name.clone())
                                .font(TextStyle::new(12., 580.))
                                .color(secondary)
                                .truncate(),
                        )
                        .child(
                            text(title.clone())
                                .font(TextStyle::new(13., 490.))
                                .color(fg)
                                .truncate(),
                        ),
                );
            }
        }
        let preview_scroll_key = format!("preview-{}", self.notifications);
        let area_scroll = col()
            .key(preview_scroll_key.clone())
            .w_full()
            .grow(1.)
            .min_h(0.)
            .scroll(ScrollSpec::default())
            .scroll_fade(ScrollFade::feather(14.))
            .child(area_inner);

        let header = row()
            .w_full()
            .center_y()
            .gap(6.)
            .child(text(title).font(TextStyle::new(15., 650.)).color(fg))
            .child(
                text(self.items().len().to_string())
                    .font(TextStyle::new(12., 540.))
                    .color(secondary),
            )
            .child(spacer())
            .child(style_segment);

        let mut children = vec![header, area_scroll];
        if let Some(err) = &self.error {
            children.push(
                text(err.clone())
                    .font(MacTypography::style(MacTextRole::Body, false))
                    .color(fg),
            );
        }
        children.push(self.preview_footer(fg, theme));
        gallery_preview_stage_shell(
            preview_w,
            body_h,
            self.dark,
            self.reduced,
            fg.alpha(if self.dark { 0.05 } else { 0.035 }),
            Some(preview_scroll_key),
            children,
        )
    }

    fn preview_footer(&self, fg: Color, theme: &MacTheme) -> El {
        let save = self.message("保存", "Save");
        let cancel = Label::Cancel.text(self.locale);
        let btn_font = MacTypography::style(MacTextRole::Body, false);
        row()
            .w_full()
            .gap(10.)
            .center_y()
            .child(spacer())
            .child(
                row()
                    .key("gallery-cancel")
                    .size(76., 32.)
                    .center()
                    .role("button")
                    .label(cancel)
                    .radius(16.)
                    .fill(fg.alpha(0.07))
                    .hover(fg.alpha(0.13))
                    .on_press(|s: &mut Self, tx: &mut Tx| {
                        s.island_studio.discard_draft();
                        tx.close_window();
                    })
                    .child(text(cancel).font(btn_font).color(fg)),
            )
            .child(
                row()
                    .key("gallery-save")
                    .size(80., 32.)
                    .center()
                    .role("button")
                    .label(save)
                    .radius(16.)
                    .fill(theme.accent_color())
                    .hover(theme.accent_color().alpha(0.88))
                    .on_press(|s: &mut Self, tx: &mut Tx| {
                        if s.island_studio.is_dirty() {
                            s.island_studio.commit_draft();
                        }
                        if let Some(save) = &s.save {
                            match save(&s.draft) {
                                Ok(()) => tx.close_window(),
                                Err(error) => s.error = Some(error),
                            }
                        } else {
                            tx.close_window();
                        }
                    })
                    .child(text(save).font(btn_font).color(Color::WHITE)),
            )
    }
}

pub fn view(s: &Gallery, cx: &mut Cx<Gallery>) -> El {
    cx.zoom(crate::tokens::shell_scale() as f32);
    let (raw_w, raw_h) = cx.window_size();
    let width = if raw_w > 100. { raw_w } else { SIZE.0 };
    let height = if raw_h > 100. { raw_h } else { SIZE.1 };
    let body_h = (height - WindowChromeConfig::UnifiedToolbar.total_header_height_dip(true)).max(1.);
    let preview_w = PREVIEW_W.min((width - SIDEBAR_W) * 0.48).max(280.);
    let lib_w = (width - SIDEBAR_W - preview_w).max(240.);
    let divider_x = if (width - SIZE.0).abs() < 1. {
        DIVIDER
    } else {
        SIDEBAR_W + lib_w
    };
    let win_size = (width, height);

    let theme = MacTheme {
        dark: s.dark,
        dpi_scale: cx.env().scale,
        reduce_transparency: s.reduced,
        ..Default::default()
    };
    configure_gallery_help_look(cx, &theme);
    let strings = s.locale.strings();
    let content = if s.island_studio.active {
        render_gallery_island_pane(s, (width - SIDEBAR_W).max(320.), body_h, &theme)
    } else {
        let main_pane = if s.workshop.active {
            render_workshop_pane(s, lib_w, body_h, &theme)
        } else {
            s.library(lib_w, body_h, divider_x, win_size, &theme)
        };
        row()
            .w_full()
            .h_full()
            .grow(1.0)
            .min_h(0.)
            .child(main_pane)
            .child(s.preview(preview_w, body_h, divider_x, win_size, &theme))
    };
    let chrome = MacWindowChrome::new(WindowChromeConfig::UnifiedToolbar)
        .title(strings.widget_gallery_title)
        .key("widget-library")
        .shadow_headroom(Some(0.))
        .hide_traffic_lights(true)
        .toolbar(MacToolbar::new().trailing_inset(WIN_CTRL_GROUP_W_DIP))
        .sidebar(gallery_navigation(s, &theme))
        .content(content)
        .build(&theme);
    let win_controls = pin_top_right_controls(
        "gallery-win-controls-top-right",
        build_caption_controls(
            "gallery",
            WinControlsStyle {
                locale: s.locale,
                dark: s.dark,
                reduce_transparency: s.reduced,
                window_active: true,
            },
            |_: &mut Gallery, tx: &mut Tx| tx.minimize(),
            |_: &mut Gallery, tx: &mut Tx| tx.toggle_maximized(),
            |_: &mut Gallery, tx: &mut Tx| tx.close_window(),
        ),
    );
    let mut layers = Vec::new();
    if let Some((item, _, [x, y])) = &s.dragging {
        s.drag_offset.snap([x - 57., y - 40.]);
        layers.push(
            el().key("gallery-drag-ghost")
                .absolute(0., 0.)
                .live_offset(&s.drag_offset)
                .size(114., 80.)
                .inert()
                .opacity(0.89)
                .child(s.face(item, "ghost", 9999, 114., 80.)),
        );
    }
    window_frame_with_controls(chrome, win_controls, layers, &theme)
}
