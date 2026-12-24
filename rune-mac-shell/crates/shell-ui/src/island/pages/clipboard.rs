//! NanoIsland v3 Page 6: Dedicated Rich Clipboard History Island.
//!
//! Pure declarative Rune UI aligned with `shell-island-core::shelf` clipboard snapshots & actions.

use macos_kit::MacTextStyleExt;
use macos_kit::icons::MacIcon;
use rune::{Color, El, Icon, ScrollSpec, TextStyle, TxHandler, col, el, icon, row, spacer, text};
use shell_island_core::{ClipboardItem, ClipboardKind, IslandAction, ShelfAction, ShelfClipSnapshot};

use crate::colors::IslandPalette;
use crate::i18n::UiLocale;
use crate::island::copy::loc4;
use crate::island::state::NanoIslandState;

use super::{press_hub_action, wheel_scroll_list};

const MAX_VISIBLE_CLIP_ROWS: usize = 30;

fn press_shelf(action: ShelfAction) -> TxHandler {
    press_hub_action(IslandAction::Shelf(action))
}

fn render_ghost_action(
    key: impl Into<String>,
    label: &'static str,
    glyph: &'static Icon,
    tint: Color,
    palette: &IslandPalette,
    action: ShelfAction,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .px(5.0)
        .py(2.0)
        .gap(3.0)
        .radius(6.0)
        .hover(palette.pill_button_bg)
        .center_y()
        .hit()
        .on_press(press_shelf(action))
        .child(icon(glyph, 10.5).color(tint))
        .child(
            text(label)
                .font(TextStyle::new(10.0, 560.0))
                .color(palette.text_secondary),
        )
}

fn render_icon_btn(
    key: String,
    label: &'static str,
    glyph: &'static Icon,
    icon_fg: Color,
    hover_bg: Color,
    action: ShelfAction,
) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .size(20.0, 20.0)
        .radius(6.0)
        .hover(hover_bg)
        .center()
        .hit()
        .on_press(press_shelf(action))
        .child(icon(glyph, 10.5).color(icon_fg))
}

fn render_top_bar(snap: &ShelfClipSnapshot, locale: UiLocale, palette: &IslandPalette) -> El {
    let count = snap.clipboard_items.len();
    let summary = if matches!(locale, UiLocale::EnUs) {
        format!("{count} items")
    } else {
        format!("{count} {}", loc4(locale, "条记录", "筆紀錄", "條記錄", "items"))
    };
    row()
        .key("island-clip-top-bar")
        .w_full()
        .gap(5.0)
        .center_y()
        .child(icon(&MacIcon::CLIPBOARD_TEXT, 11.5).color(palette.accent_hud))
        .child(
            text(summary)
                .font(TextStyle::new(10.5, 560.0).tabular_nums())
                .color(palette.text_secondary),
        )
        .child(spacer())
        .child(render_ghost_action(
            "island-clip-clear-unpinned",
            loc4(
                locale,
                "清空未固定",
                "清空未釘選",
                "清空未固定",
                "Clear Unpinned",
            ),
            &MacIcon::BROOM_CLEAN,
            palette.accent_warning,
            palette,
            ShelfAction::ClearUnpinnedClips,
        ))
}

fn render_clip_trailing(
    idx: usize,
    item: &ClipboardItem,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    let mut trailing = row().gap(2.0).center_y();
    if item.kind == ClipboardKind::ImageThumb {
        trailing = trailing
            .child(render_ghost_action(
                format!("island-clip-ocr-{idx}"),
                "OCR",
                &MacIcon::OCR_TEXT_VIEWFINDER,
                palette.accent_ai,
                palette,
                ShelfAction::OcrExtractText {
                    path_or_clip_id: item.id.clone(),
                },
            ))
            .child(render_ghost_action(
                format!("island-clip-pin-img-{idx}"),
                loc4(locale, "贴图", "釘圖", "貼圖", "Pin"),
                &MacIcon::PIN,
                palette.accent_health,
                palette,
                ShelfAction::PinImageToDesktop {
                    path_or_clip_id: item.id.clone(),
                },
            ));
    }
    let pin_fg = if item.pinned {
        palette.accent_otp
    } else {
        palette.text_muted
    };
    trailing
        .child(render_icon_btn(
            format!("island-clip-toggle-pin-{idx}"),
            if item.pinned {
                loc4(locale, "取消固定", "取消釘選", "取消固定", "Unpin")
            } else {
                loc4(locale, "固定条目", "釘選項目", "固定項目", "Pin item")
            },
            &MacIcon::PIN_TACK,
            pin_fg,
            palette.pill_button_bg,
            ShelfAction::TogglePinClipItem(item.id.clone()),
        ))
        .child(render_icon_btn(
            format!("island-clip-delete-{idx}"),
            loc4(
                locale,
                "删除剪贴板条目",
                "刪除剪貼簿項目",
                "刪除剪貼簿項目",
                "Delete clipboard item",
            ),
            &MacIcon::XMARK,
            palette.text_muted,
            palette.accent_danger.alpha(0.20),
            ShelfAction::DeleteClipItem(item.id.clone()),
        ))
}

fn render_clipboard_row(
    idx: usize,
    item: &ClipboardItem,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    let is_image = item.kind == ClipboardKind::ImageThumb;
    let (lead_glyph, lead_fg) = if item.pinned {
        (&MacIcon::PIN_TACK, palette.accent_otp)
    } else if is_image {
        (&MacIcon::PHOTO, palette.accent_health)
    } else {
        (&MacIcon::COPY_DOC, palette.text_muted)
    };
    let preview_text = if item.preview.trim().is_empty() {
        if is_image {
            loc4(
                locale,
                "图片剪贴板项",
                "圖片剪貼簿項目",
                "圖片剪貼簿項目",
                "Image clip",
            )
            .to_owned()
        } else {
            loc4(locale, "(空文本)", "(空文字)", "(空文字)", "(Empty)").to_owned()
        }
    } else {
        item.preview.clone()
    };
    let copy_prefix = loc4(locale, "点击复制", "點擊複製", "點擊複製", "Copy");

    let mut copy_area = row()
        .key(format!("island-clip-copy-{idx}"))
        .role("button")
        .label(format!("{copy_prefix} {preview_text}"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(6.0)
        .px(4.0)
        .py(2.5)
        .radius(6.0)
        .hover(palette.card_subtle_bg)
        .center_y()
        .hit()
        .on_press(press_shelf(ShelfAction::CopyClipItem(item.id.clone())))
        .child(icon(lead_glyph, 12.0).color(lead_fg))
        .child(
            text(preview_text)
                .font(TextStyle::new(11.0, if item.pinned { 620.0 } else { 500.0 }))
                .color(palette.text_primary)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        );
    if !item.source_app.trim().is_empty() {
        copy_area = copy_area.child(
            text(item.source_app.clone())
                .font(TextStyle::new(10.0, 460.0))
                .color(palette.text_muted)
                .max_w(72.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    }

    row()
        .key(format!("island-clip-row-{idx}"))
        .w_full()
        .px(4.0)
        .py(3.0)
        .gap(5.0)
        .radius(7.0)
        .hover(palette.card_subtle_bg)
        .center_y()
        .child(copy_area)
        .child(render_clip_trailing(idx, item, locale, palette))
}

/// Renders the dedicated NanoIsland v3 Rich Clipboard History page.
pub fn render_clipboard_page(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let snap = &s.hub.shelf;
    let locale = s.locale;

    let body = if snap.clipboard_items.is_empty() {
        let msg = if snap.clipboard_enabled {
            loc4(
                locale,
                "暂无剪贴板历史记录",
                "尚無剪貼簿歷史紀錄",
                "暫無剪貼簿歷史記錄",
                "No clipboard history yet",
            )
        } else {
            loc4(
                locale,
                "剪贴板录制已暂停",
                "剪貼簿記錄已暫停",
                "剪貼簿記錄已暫停",
                "Clipboard recording paused",
            )
        };
        col()
            .key("island-clip-empty")
            .w_full()
            .grow(1.0)
            .py(12.0)
            .gap(5.0)
            .center()
            .child(icon(&MacIcon::CLIPBOARD_TEXT, 19.0).color(palette.text_muted))
            .child(
                text(msg)
                    .font(TextStyle::new(11.5, 580.0))
                    .color(palette.text_secondary),
            )
    } else {
        let mut list = col().key("island-clip-list").w_full().gap(2.0);
        for (idx, item) in snap
            .clipboard_items
            .iter()
            .take(MAX_VISIBLE_CLIP_ROWS)
            .enumerate()
        {
            if idx > 0 {
                list = list.child(el().w_full().h(0.5).fill(palette.divider.alpha(0.55)));
            }
            list = list.child(render_clipboard_row(idx, item, locale, palette));
        }
        col()
            .key("island-clip-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .hit()
            .on_wheel_handler(wheel_scroll_list("island-clip-scroll"))
            .child(list)
    };

    col()
        .key("island-page-clipboard")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0)
        .child(render_top_bar(snap, locale, palette))
        .child(body)
}
