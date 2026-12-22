//! Pure declarative Widget Workshop & Local DIY Studio pane embedded inside `gallery_window`.
#![forbid(unsafe_code)]

use crate::{
    UiLocale,
    colors::{fg_primary, fg_secondary, popover_card_border},
    popover::gallery_window::{Gallery, Item},
};
use macos_kit::{MacTheme, icons::MacIcon};
use rune::{Color, El, ScrollFade, ScrollSpec, TextStyle, col, el, icon, row, spacer, text};
use shell_widget_ir::{WidgetSize, WidgetTree};
use std::{collections::BTreeMap, sync::Arc};

use crate::widget_renderer::WidgetGalleryTemplate;

/// One community or curated Workshop catalog entry shown in the Workshop pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkshopCatalogItemView {
    pub id: String,
    pub name: String,
    pub description: String,
    pub author: String,
    pub version: String,
    pub permissions: Vec<String>,
    pub allow_domains: Vec<String>,
    pub sizes: Vec<WidgetSize>,
    pub installed: bool,
    pub script_url: String,
}

/// One user-authored custom `.rn` script discovered under `%APPDATA%\rune-mac-shell\widgets\`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomWidgetStatusView {
    pub widget_id: String,
    pub display_name: String,
    pub description: String,
    pub sizes: Vec<WidgetSize>,
    pub permissions: Vec<String>,
    pub compile_error: Option<String>,
}

/// Pre-install security review payload displayed before writing any third-party `.rn` script.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkshopPendingReview {
    pub widget_id: String,
    pub display_name: String,
    pub author: String,
    pub description: String,
    pub permissions: Vec<String>,
    pub allow_domains: Vec<String>,
    pub source_ref: String,
    pub is_url: bool,
}

/// User action dispatched from the pure UI Workshop pane to `shell-app`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkshopAction {
    CreateStarter {
        template_index: usize,
        custom_name: String,
    },
    ReviewCatalogItem {
        catalog_id: String,
    },
    ReviewUrl {
        url: String,
    },
    ConfirmInstall {
        source_ref: String,
        is_url: bool,
    },
    DeleteCustom {
        widget_id: String,
    },
    EditCustom {
        widget_id: String,
    },
    OpenScriptsFolder,
    RefreshCatalog {
        remote: bool,
    },
    ToggleDevMode,
}

/// Updated Workshop + template snapshot returned synchronously after executing a [`WorkshopAction`].
#[derive(Clone, Default)]
pub struct WorkshopSyncResult {
    pub templates: Option<Vec<WidgetGalleryTemplate>>,
    pub trees: Option<BTreeMap<(String, WidgetSize), WidgetTree>>,
    pub custom_widgets: Option<Vec<CustomWidgetStatusView>>,
    pub catalog: Option<Vec<WorkshopCatalogItemView>>,
    pub pending_review: Option<WorkshopPendingReview>,
    pub clear_review: bool,
    pub dev_mode: Option<bool>,
    pub notice: Option<String>,
}

pub type WorkshopCallback =
    Arc<dyn Fn(WorkshopAction) -> Result<WorkshopSyncResult, String> + Send + Sync>;

/// State slice embedded inside [`Gallery`] for Workshop & DIY management.
#[derive(Default)]
pub struct WorkshopState {
    pub active: bool,
    pub dev_mode: bool,
    pub custom_widgets: Vec<CustomWidgetStatusView>,
    pub catalog: Vec<WorkshopCatalogItemView>,
    pub pending_review: Option<WorkshopPendingReview>,
    pub notice: Option<String>,
    pub diy_name_input: rune::TextEdit,
    pub url_input: rune::TextEdit,
    pub on_action: Option<WorkshopCallback>,
}

impl Gallery {
    pub fn select_workshop(&mut self) {
        self.island_studio.active = false;
        self.workshop.active = true;
        self.category = None;
        self.dragging = None;
        self.error = None;
    }

    pub fn dispatch_workshop(&mut self, action: WorkshopAction) {
        self.error = None;
        let Some(cb) = self.workshop.on_action.clone() else {
            return;
        };
        match cb(action) {
            Ok(res) => {
                if let Some(templates) = res.templates {
                    self.templates = templates;
                }
                if let Some(trees) = res.trees {
                    self.trees = trees;
                }
                if let Some(custom) = res.custom_widgets {
                    self.workshop.custom_widgets = custom;
                }
                if let Some(catalog) = res.catalog {
                    self.workshop.catalog = catalog;
                }
                if res.clear_review {
                    self.workshop.pending_review = None;
                }
                if let Some(review) = res.pending_review {
                    self.workshop.pending_review = Some(review);
                }
                if let Some(dev) = res.dev_mode {
                    self.workshop.dev_mode = dev;
                }
                self.workshop.notice = res.notice;
            }
            Err(err) => {
                self.workshop.notice = Some(err);
            }
        }
    }
}

fn tr(locale: UiLocale, zh: &'static str, en: &'static str) -> &'static str {
    if locale.is_chinese() { zh } else { en }
}

fn pill_button(
    key: impl Into<String>,
    label: &str,
    accent_fill: bool,
    fg: Color,
    theme: &MacTheme,
    on_press: impl Fn(&mut Gallery) + 'static,
) -> El {
    let accent = theme.accent_color();
    let (bg, hover, txt) = if accent_fill {
        (accent, accent.alpha(0.86), Color::WHITE)
    } else {
        (fg.alpha(0.08), fg.alpha(0.15), fg)
    };
    row()
        .key(key.into())
        .h(28.)
        .px(11.)
        .radius(14.)
        .center()
        .role("button")
        .label(label)
        .fill(bg)
        .hover(hover)
        .on_press(on_press)
        .child(text(label).font(TextStyle::new(11.5, 560.)).color(txt))
}

fn island_badge(locale: UiLocale, theme: &MacTheme) -> El {
    let accent = theme.accent_color();
    row()
        .h(18.)
        .px(6.)
        .gap(3.)
        .center()
        .radius(9.)
        .fill(accent.alpha(0.14))
        .child(icon(&MacIcon::ISLAND_PILL, 10.).color(accent))
        .child(
            text(locale.strings().gallery_island_badge)
                .font(TextStyle::new(10., 600.))
                .color(accent),
        )
}

fn perm_badges(perms: &[String], domains: &[String], fg: Color, theme: &MacTheme) -> El {
    let accent = theme.accent_color();
    let mut strip = row().w_full().gap(5.).center_y();
    if perms.is_empty() {
        strip = strip.child(
            el().px(7.)
                .py(2.)
                .radius(8.)
                .fill(fg.alpha(0.07))
                .child(text("无特殊权限").font(TextStyle::new(10., 500.)).color(fg.alpha(0.68))),
        );
    } else {
        for p in perms.iter().take(4) {
            strip = strip.child(
                el().px(7.)
                    .py(2.)
                    .radius(8.)
                    .fill(accent.alpha(0.13))
                    .child(text(p.clone()).font(TextStyle::new(10., 560.)).color(accent)),
            );
        }
    }
    for d in domains.iter().take(2) {
        strip = strip.child(
            el().px(7.)
                .py(2.)
                .radius(8.)
                .fill(Color::p3(0.19, 0.82, 0.35).alpha(0.16))
                .child(
                    text(d.clone())
                        .font(TextStyle::new(10., 540.))
                        .color(Color::p3(0.11, 0.60, 0.24)),
                ),
        );
    }
    strip
}

/// Renders the Workshop & Local DIY Studio main column inside the Widget Gallery window.
pub fn render_workshop_pane(s: &Gallery, lib_w: f32, body_h: f32, theme: &MacTheme) -> El {
    let fg = fg_primary(s.dark);
    let secondary = fg_secondary(s.dark);
    let border = popover_card_border(s.dark);
    let loc = s.locale;

    let header = col()
        .w_full()
        .gap(8.)
        .child(
            col()
                .w_full()
                .gap(2.)
                .child(
                    text(tr(loc, "创意工坊 & DIY 小组件", "Widget Workshop & DIY"))
                        .font(TextStyle::new(15., 660.))
                        .color(fg),
                )
                .child(
                    text(tr(
                        loc,
                        "纯 Rust Rune 沙盒运行时 · 保存 .rn 即 100ms 热重载",
                        "Sandboxed Rune runtime · Save .rn for instant hot-reload",
                    ))
                    .font(TextStyle::new(11., 450.))
                    .color(secondary)
                    .truncate(),
                ),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.)
                .child(pill_button(
                    "ws-sync",
                    tr(loc, "同步工坊", "Sync"),
                    false,
                    fg,
                    theme,
                    |g| g.dispatch_workshop(WorkshopAction::RefreshCatalog { remote: true }),
                ))
                .child(pill_button(
                    "ws-open-dir",
                    tr(loc, "脚本目录", "Scripts Dir"),
                    false,
                    fg,
                    theme,
                    |g| g.dispatch_workshop(WorkshopAction::OpenScriptsFolder),
                ))
                .child(pill_button(
                    "ws-dev-mode",
                    if s.workshop.dev_mode {
                        tr(loc, "Dev: 开", "Dev: On")
                    } else {
                        tr(loc, "Dev: 关", "Dev: Off")
                    },
                    s.workshop.dev_mode,
                    fg,
                    theme,
                    |g| g.dispatch_workshop(WorkshopAction::ToggleDevMode),
                ))
                .child(pill_button(
                    "ws-filter-island",
                    loc.strings().gallery_filter_island,
                    s.island_only,
                    fg,
                    theme,
                    |g| g.island_only = !g.island_only,
                )),
        );

    let mut content = col().w_full().gap(14.).pb(22.);

    if let Some(msg) = &s.workshop.notice {
        content = content.child(
            row()
                .key("ws-notice-banner")
                .w_full()
                .px(12.)
                .py(8.)
                .radius(11.)
                .fill(theme.accent_color().alpha(0.12))
                .border(1., theme.accent_color().alpha(0.28))
                .child(text(msg.clone()).font(TextStyle::new(11.5, 520.)).color(fg)),
        );
    }

    if let Some(review) = &s.workshop.pending_review {
        content = content.child(render_review_card(review, loc, fg, secondary, theme));
    }

    content = content.child(render_starter_section(s, fg, secondary, border, theme));
    content = content.child(render_custom_section(s, fg, secondary, border, theme));
    content = content.child(render_catalog_section(s, fg, secondary, border, theme));

    let scroll = col()
        .key("workshop-main-scroll")
        .w_full()
        .grow(1.)
        .min_h(0.)
        .scroll(ScrollSpec::default())
        .scroll_fade(ScrollFade::feather(14.))
        .child(content);

    col()
        .key("gallery-workshop-pane")
        .w(lib_w)
        .h(body_h)
        .min_h(0.)
        .px(18.)
        .pt(14.)
        .gap(12.)
        .child(header)
        .child(scroll)
}

fn render_review_card(
    review: &WorkshopPendingReview,
    loc: UiLocale,
    fg: Color,
    secondary: Color,
    theme: &MacTheme,
) -> El {
    let src_ref = review.source_ref.clone();
    let is_url = review.is_url;
    col()
        .key("ws-security-review")
        .w_full()
        .padding(14.)
        .gap(8.)
        .radius(14.)
        .continuous_corners()
        .fill(theme.accent_color().alpha(0.11))
        .border(1.2, theme.accent_color().alpha(0.45))
        .child(
            row()
                .w_full()
                .center_y()
                .gap(6.)
                .child(icon(&MacIcon::SHIELD_CHECK, 14.).color(theme.accent_color()))
                .child(
                    text(tr(
                        loc,
                        "安装前沙盒安全审阅",
                        "Pre-Install Sandbox Security Review",
                    ))
                    .font(TextStyle::new(13., 650.))
                    .color(fg),
                ),
        )
        .child(
            text(format!(
                "{} ({}) · {}",
                review.display_name, review.widget_id, review.author
            ))
            .font(TextStyle::new(12., 580.))
            .color(fg)
            .truncate(),
        )
        .child(
            text(review.description.clone())
                .font(TextStyle::new(11., 440.))
                .color(secondary)
                .truncate(),
        )
        .child(perm_badges(&review.permissions, &review.allow_domains, fg, theme))
        .child(
            row()
                .w_full()
                .gap(8.)
                .child(spacer())
                .child(pill_button(
                    "ws-review-cancel",
                    tr(loc, "取消", "Cancel"),
                    false,
                    fg,
                    theme,
                    |g| g.workshop.pending_review = None,
                ))
                .child(pill_button(
                    "ws-review-confirm",
                    tr(loc, "确认并安装", "Confirm & Install"),
                    true,
                    fg,
                    theme,
                    move |g| {
                        g.dispatch_workshop(WorkshopAction::ConfirmInstall {
                            source_ref: src_ref.clone(),
                            is_url,
                        });
                    },
                )),
        )
}

fn render_starter_section(
    s: &Gallery,
    fg: Color,
    secondary: Color,
    border: Color,
    theme: &MacTheme,
) -> El {
    let loc = s.locale;
    let templates = [
        (0usize, tr(loc, "+ 打卡计数器", "+ Counter")),
        (1usize, tr(loc, "+ 目标倒数日", "+ Countdown")),
        (2usize, tr(loc, "+ API 看板", "+ API Pulse")),
    ];
    let mut btn_row = row().w_full().gap(8.).center_y();
    for (idx, lbl) in templates {
        btn_row = btn_row.child(pill_button(
            format!("ws-new-tpl-{idx}"),
            lbl,
            idx == 0,
            fg,
            theme,
            move |g| {
                let custom_name = g.workshop.diy_name_input.text.trim().to_string();
                g.dispatch_workshop(WorkshopAction::CreateStarter {
                    template_index: idx,
                    custom_name,
                });
                g.workshop.diy_name_input = Default::default();
            },
        ));
    }

    col()
        .key("ws-starter-card")
        .w_full()
        .padding(13.)
        .gap(10.)
        .radius(14.)
        .continuous_corners()
        .fill(fg.alpha(0.045))
        .border(1., border)
        .child(
            text(tr(loc, "快速创建 DIY 小组件", "Create a DIY Widget"))
                .font(TextStyle::new(13., 630.))
                .color(fg),
        )
        .child(
            row()
                .w_full()
                .h(32.)
                .px(10.)
                .radius(10.)
                .center_y()
                .fill(fg.alpha(0.06))
                .child(
                    rune::text_input(&s.workshop.diy_name_input, TextStyle::new(12.5, 440.))
                        .key("ws-diy-name-input")
                        .single_line()
                        .grow(1.)
                        .label(tr(loc, "自定义小组件名称（可选）", "Custom widget name (optional)"))
                        .color(fg)
                        .placeholder(
                            tr(
                                loc,
                                "输入显示名称（留空使用默认名），然后点击下方脚手架生成 .rn",
                                "Optional display name, then pick a starter scaffold below",
                            ),
                            secondary,
                        )
                        .on_edit(|g: &mut Gallery| &mut g.workshop.diy_name_input),
                ),
        )
        .child(btn_row)
}

fn render_custom_section(
    s: &Gallery,
    fg: Color,
    secondary: Color,
    border: Color,
    theme: &MacTheme,
) -> El {
    let loc = s.locale;
    let mut box_el = col()
        .key("ws-custom-list")
        .w_full()
        .padding(13.)
        .gap(10.)
        .radius(14.)
        .continuous_corners()
        .fill(fg.alpha(0.045))
        .border(1., border)
        .child(
            row()
                .w_full()
                .center_y()
                .child(
                    text(tr(loc, "我的 DIY 小组件", "My DIY Widgets"))
                        .font(TextStyle::new(13., 630.))
                        .color(fg),
                )
                .child(spacer())
                .child(
                    text(format!("{}", s.workshop.custom_widgets.len()))
                        .font(TextStyle::new(11.5, 560.))
                        .color(secondary),
                ),
        );

    if s.workshop.custom_widgets.is_empty() {
        box_el = box_el.child(
            text(tr(
                loc,
                "还没有自定义 .rn 小组件。点击上方模板一键生成，或从下方工坊安装。",
                "No custom .rn widgets yet. Create one above or install from the Workshop below.",
            ))
            .font(TextStyle::new(11.5, 440.))
            .color(secondary),
        );
        return box_el;
    }

    for (idx, w) in s.workshop.custom_widgets.iter().enumerate() {
        let island_ready = w.sizes.iter().any(|sz| sz.is_island());
        if s.island_only && !island_ready {
            continue;
        }
        let wid = w.widget_id.clone();
        let wid_edit = wid.clone();
        let wid_del = wid.clone();
        let add_item = Item {
            existing: None,
            widget: wid.clone(),
            size: w
                .sizes
                .iter()
                .copied()
                .find(|sz| !sz.is_island() && sz.is_accessory() == s.notifications)
                .or_else(|| w.sizes.iter().copied().find(|sz| !sz.is_island()))
                .or_else(|| w.sizes.first().copied())
                .unwrap_or(WidgetSize::Small),
            name: w.display_name.clone(),
        };
        let mut title_row = row()
            .w_full()
            .center_y()
            .gap(6.)
            .child(
                text(w.display_name.clone())
                    .font(TextStyle::new(12.5, 600.))
                    .color(fg)
                    .truncate(),
            )
            .child(
                text(format!("{}.rn", w.widget_id))
                    .font(TextStyle::new(10.5, 460.))
                    .color(secondary),
            );
        if island_ready {
            title_row = title_row.child(island_badge(loc, theme));
        }
        let mut item_col = col()
            .key(format!("ws-custom-{idx}"))
            .w_full()
            .padding(10.)
            .gap(6.)
            .radius(11.)
            .fill(fg.alpha(0.045))
            .child(
                title_row
                    .child(spacer())
                    .child(pill_button(
                        format!("ws-add-custom-{idx}"),
                        tr(loc, "+ 添加", "+ Add"),
                        true,
                        fg,
                        theme,
                        move |g| {
                            g.notifications = add_item.size.is_accessory();
                            let at = if g.notifications {
                                g.draft.accessories.len()
                            } else {
                                g.draft.desktop.len()
                            };
                            if g.notifications {
                                g.draft.accessories.insert(at, add_item.clone());
                            } else {
                                g.draft.desktop.insert(at, add_item.clone());
                            }
                        },
                    ))
                    .child(pill_button(
                        format!("ws-edit-custom-{idx}"),
                        tr(loc, "编辑", "Edit"),
                        false,
                        fg,
                        theme,
                        move |g| {
                            g.dispatch_workshop(WorkshopAction::EditCustom {
                                widget_id: wid_edit.clone(),
                            });
                        },
                    ))
                    .child(pill_button(
                        format!("ws-del-custom-{idx}"),
                        tr(loc, "删除", "Delete"),
                        false,
                        fg,
                        theme,
                        move |g| {
                            g.dispatch_workshop(WorkshopAction::DeleteCustom {
                                widget_id: wid_del.clone(),
                            });
                        },
                    )),
            );
        if let Some(err) = &w.compile_error {
            item_col = item_col.child(
                text(err.clone())
                    .font(TextStyle::new(10.5, 500.))
                    .color(Color::p3(1.0, 0.27, 0.23)),
            );
        } else if !w.description.is_empty() {
            item_col = item_col.child(
                text(w.description.clone())
                    .font(TextStyle::new(11., 440.))
                    .color(secondary)
                    .truncate(),
            );
        }
        box_el = box_el.child(item_col);
    }
    box_el
}

fn render_catalog_section(
    s: &Gallery,
    fg: Color,
    secondary: Color,
    border: Color,
    theme: &MacTheme,
) -> El {
    let loc = s.locale;
    let url_bar = row()
        .w_full()
        .gap(8.)
        .center_y()
        .child(
            row()
                .grow(1.)
                .h(32.)
                .px(10.)
                .radius(10.)
                .center_y()
                .fill(fg.alpha(0.06))
                .child(
                    rune::text_input(&s.workshop.url_input, TextStyle::new(12., 440.))
                        .key("ws-url-input")
                        .single_line()
                        .grow(1.)
                        .label(tr(loc, "HTTPS .rn 脚本直链", "HTTPS .rn script URL"))
                        .color(fg)
                        .placeholder(
                            tr(
                                loc,
                                "粘贴社区 https://.../*.rn 直链并安全检查导入",
                                "Paste a community https://.../*.rn URL to review & install",
                            ),
                            secondary,
                        )
                        .on_edit(|g: &mut Gallery| &mut g.workshop.url_input),
                ),
        )
        .child(pill_button(
            "ws-import-url",
            tr(loc, "审阅导入", "Review URL"),
            false,
            fg,
            theme,
            |g| {
                let url = g.workshop.url_input.text.trim().to_string();
                if !url.is_empty() {
                    g.dispatch_workshop(WorkshopAction::ReviewUrl { url });
                }
            },
        ));

    let mut sec = col()
        .key("ws-catalog-section")
        .w_full()
        .padding(13.)
        .gap(10.)
        .radius(14.)
        .continuous_corners()
        .fill(fg.alpha(0.045))
        .border(1., border)
        .child(
            text(tr(loc, "精选社区创意工坊", "Curated Community Workshop"))
                .font(TextStyle::new(13., 630.))
                .color(fg),
        )
        .child(url_bar);

    for (idx, entry) in s.workshop.catalog.iter().enumerate() {
        let island_ready = entry.sizes.iter().any(|sz| sz.is_island());
        if s.island_only && !island_ready {
            continue;
        }
        let cid = entry.id.clone();
        let installed = entry.installed;
        let mut head_row = row()
            .w_full()
            .center_y()
            .gap(6.)
            .child(
                text(entry.name.clone())
                    .font(TextStyle::new(12.5, 600.))
                    .color(fg),
            )
            .child(
                text(format!("v{} · {}", entry.version, entry.author))
                    .font(TextStyle::new(10.5, 450.))
                    .color(secondary),
            );
        if island_ready {
            head_row = head_row.child(island_badge(loc, theme));
        }
        sec = sec.child(
            col()
                .key(format!("ws-cat-{idx}"))
                .w_full()
                .padding(10.)
                .gap(6.)
                .radius(11.)
                .fill(fg.alpha(0.045))
                .child(
                    head_row
                        .child(spacer())
                        .child(pill_button(
                            format!("ws-install-cat-{idx}"),
                            if installed {
                                tr(loc, "已安装 · 更新", "Installed · Update")
                            } else {
                                tr(loc, "审阅并安装", "Review & Install")
                            },
                            !installed,
                            fg,
                            theme,
                            move |g| {
                                g.dispatch_workshop(WorkshopAction::ReviewCatalogItem {
                                    catalog_id: cid.clone(),
                                });
                            },
                        )),
                )
                .child(
                    text(entry.description.clone())
                        .font(TextStyle::new(11., 440.))
                        .color(secondary),
                )
                .child(perm_badges(&entry.permissions, &entry.allow_domains, fg, theme)),
        );
    }
    sec
}
