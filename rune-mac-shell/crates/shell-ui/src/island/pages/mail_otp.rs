//! NanoIsland v2 Page 2: Multi-Account IMAP Mail & OTP Verification Code Hub.
//!
//! Pure declarative Rune UI aligned with `shell-island-core::mail` snapshots and actions,
//! styled with a content-first frameless layout where the island shell is the sole outer frame.

use std::time::Duration;

use macos_kit::MacTextStyleExt;
use macos_kit::icons::MacIcon;
use rune::{Color, El, Icon, ScrollSpec, TextStyle, Tx, col, el, icon, row, spacer, text};
use shell_island_core::{
    IslandAction, MailAction, MailDetail, MailFilterMode, MailSnapshot, MailSummary, OtpCard,
};

use crate::colors::IslandPalette;
use crate::i18n::UiLocale;
use crate::island::copy::loc4;
use crate::island::state::NanoIslandState;

const MAX_MAIL_ROWS_WITH_OTP: usize = 12;
const MAX_MAIL_ROWS_NO_OTP: usize = 15;
const MAX_DETAIL_PARAGRAPHS: usize = 16;
const MAX_DETAIL_LINKS: usize = 3;

fn dispatch_mail(state: &mut NanoIslandState, tx: &mut Tx, action: MailAction) {
    state.dispatch_hub_action(IslandAction::Mail(action));
    tx.wake_after(Duration::ZERO);
}

fn render_otp_controls(otp: &OtpCard, locale: UiLocale, palette: &IslandPalette) -> El {
    if otp.masked {
        let reveal_id = otp.mail_id.clone();
        return row()
            .gap(6.0)
            .center_y()
            .child(
                text("••••••")
                    .font(TextStyle::new(16.5, 740.0).mono().tabular_nums())
                    .color(palette.accent_otp),
            )
            .child(
                row()
                    .key("island-mail-otp-reveal")
                    .role("button")
                    .label(loc4(locale, "查看验证码", "檢視驗證碼", "查看驗證碼", "Reveal OTP"))
                    .px(6.0)
                    .py(2.5)
                    .gap(3.5)
                    .radius(6.0)
                    .hover(palette.pill_button_bg)
                    .center_y()
                    .hit()
                    .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
                        dispatch_mail(state, tx, MailAction::RevealOtp(reveal_id.clone()));
                    })
                    .child(icon(&MacIcon::EYE, 11.5).color(palette.accent_otp))
                    .child(
                        text(loc4(locale, "查看", "檢視", "查看", "Show"))
                            .font(TextStyle::new(11.0, 620.0))
                            .color(palette.accent_otp),
                    ),
            );
    }

    let copy_code = otp.code.clone();
    let copy_prefix = loc4(locale, "点击复制验证码", "點擊複製驗證碼", "點擊複製驗證碼", "Copy OTP");
    row()
        .gap(7.0)
        .center_y()
        .child(
            row()
                .key("island-mail-otp-copy")
                .role("button")
                .label(format!("{copy_prefix} {}", otp.code))
                .px(6.0)
                .py(2.0)
                .gap(5.0)
                .radius(6.0)
                .hover(palette.pill_button_bg)
                .center_y()
                .hit()
                .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
                    dispatch_mail(state, tx, MailAction::CopyOtp(copy_code.clone()));
                })
                .child(
                    text(otp.code.clone())
                        .font(TextStyle::new(17.5, 760.0).mono().tabular_nums())
                        .color(palette.accent_otp),
                )
                .child(icon(&MacIcon::COPY_DOC, 11.5).color(palette.accent_otp.alpha(0.80))),
        )
        .child(
            text(format!("{}s", otp.auto_hide_remaining_secs))
                .font(TextStyle::new(10.5, 520.0).tabular_nums())
                .color(palette.text_muted),
        )
}

fn render_otp_strip(otp: &OtpCard, locale: UiLocale, palette: &IslandPalette) -> El {
    let source = match (otp.sender.trim().is_empty(), otp.subject.trim().is_empty()) {
        (false, false) => format!("{} · {}", otp.sender.trim(), otp.subject.trim()),
        (false, true) => otp.sender.trim().to_owned(),
        (true, false) => otp.subject.trim().to_owned(),
        (true, true) => loc4(locale, "安全验证", "安全驗證", "安全驗證", "Security").to_owned(),
    };
    let strip = row()
        .key("island-mail-otp-card")
        .w_full()
        .px(4.0)
        .py(2.0)
        .gap(8.0)
        .center_y()
        .child(icon(&MacIcon::KEY_OTP, 14.0).color(palette.accent_otp))
        .child(
            row()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(4.0)
                .center_y()
                .child(
                    text(loc4(locale, "验证码", "驗證碼", "驗證碼", "OTP"))
                        .font(TextStyle::new(11.5, 640.0))
                        .color(palette.accent_otp),
                )
                .child(
                    text(format!("· {source}"))
                        .font(TextStyle::new(11.0, 500.0))
                        .color(palette.text_secondary)
                        .truncate()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0),
                ),
        )
        .child(render_otp_controls(otp, locale, palette));

    col()
        .w_full()
        .gap(5.0)
        .child(strip)
        .child(el().w_full().h(0.75).fill(palette.divider))
}

fn render_filter_tab(
    key: &'static str,
    label: String,
    active: bool,
    mode: MailFilterMode,
    palette: &IslandPalette,
) -> El {
    let fg = if active { palette.accent_mail } else { palette.text_secondary };
    let underline = if active { palette.accent_mail } else { Color::TRANSPARENT };
    col()
        .key(key)
        .role("tab")
        .label(label.clone())
        .px(6.0)
        .py(2.5)
        .gap(2.5)
        .radius(6.0)
        .hover(palette.pill_button_bg)
        .center()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_mail(state, tx, MailAction::SetFilter(mode));
        })
        .child(
            text(label)
                .font(TextStyle::new(11.0, if active { 660.0 } else { 500.0 }).tabular_nums())
                .color(fg),
        )
        .child(el().w(16.0).h(2.0).radius(1.0).fill(underline))
}

fn render_toolbar_btn(
    key: &'static str,
    label: &'static str,
    glyph: &'static Icon,
    tint: Color,
    palette: &IslandPalette,
    action: MailAction,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .px(6.0)
        .py(3.0)
        .gap(4.0)
        .radius(6.0)
        .hover(palette.pill_button_bg)
        .center_y()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_mail(state, tx, action.clone());
        })
        .child(icon(glyph, 11.5).color(tint))
        .child(
            text(label)
                .font(TextStyle::new(10.5, 540.0))
                .color(palette.text_secondary),
        )
}

fn render_filter_bar(snap: &MailSnapshot, locale: UiLocale, palette: &IslandPalette) -> El {
    let unread_lbl = loc4(locale, "未读", "未讀", "未讀", "Unread");
    row()
        .key("island-mail-filter-bar")
        .w_full()
        .gap(4.0)
        .center_y()
        .child(render_filter_tab(
            "island-mail-filter-all",
            loc4(locale, "全部", "全部", "全部", "All").to_owned(),
            snap.filter == MailFilterMode::All,
            MailFilterMode::All,
            palette,
        ))
        .child(render_filter_tab(
            "island-mail-filter-unread",
            format!("{unread_lbl} ({})", snap.unread_count),
            snap.filter == MailFilterMode::Unread,
            MailFilterMode::Unread,
            palette,
        ))
        .child(render_filter_tab(
            "island-mail-filter-trash",
            loc4(locale, "回收站", "垃圾桶", "垃圾桶", "Trash").to_owned(),
            snap.filter == MailFilterMode::Trash,
            MailFilterMode::Trash,
            palette,
        ))
        .child(spacer())
        .child(render_toolbar_btn(
            "island-mail-mark-all-read",
            loc4(locale, "全部已读", "全部已讀", "全部已讀", "Read All"),
            &MacIcon::CHECKMARK_CIRCLE,
            palette.accent_mail,
            palette,
            MailAction::MarkAllRead,
        ))
        .child(render_toolbar_btn(
            "island-mail-refresh",
            loc4(locale, "刷新", "重新整理", "重新整理", "Refresh"),
            &MacIcon::REFRESH,
            palette.text_secondary,
            palette,
            MailAction::RefreshAll,
        ))
}

fn render_detail_header(detail: &MailDetail, locale: UiLocale, palette: &IslandPalette) -> El {
    let full_id = detail.mail_id.clone();
    let subject = if detail.subject.trim().is_empty() {
        loc4(locale, "(无主题)", "(無主旨)", "(無主題)", "(No Subject)").to_owned()
    } else {
        detail.subject.clone()
    };
    let sub_line = if detail.received_text.trim().is_empty() {
        detail.sender.clone()
    } else {
        format!("{} · {}", detail.sender.trim(), detail.received_text.trim())
    };
    let back_btn = render_toolbar_btn(
        "island-mail-detail-back",
        loc4(locale, "返回", "返回", "返回", "Back"),
        &MacIcon::CHEVRON_LEFT,
        palette.text_secondary,
        palette,
        MailAction::CloseDetail,
    );
    let popout_btn = row()
        .key("island-mail-detail-popout")
        .role("button")
        .label(loc4(
            locale,
            "打开独立全文窗",
            "開啟獨立全文視窗",
            "開啟獨立全文視窗",
            "Open Full Reader",
        ))
        .px(6.0)
        .py(3.0)
        .gap(4.0)
        .radius(6.0)
        .hover(palette.pill_button_bg)
        .center_y()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_mail(state, tx, MailAction::OpenFullReaderWindow(full_id.clone()));
        })
        .child(icon(&MacIcon::DETACH_FLOAT, 11.0).color(palette.accent_mail))
        .child(
            text(loc4(locale, "独立全文窗", "獨立全文", "獨立全文", "Pop Out"))
                .font(TextStyle::new(10.5, 600.0))
                .color(palette.accent_mail),
        );

    row()
        .key("island-mail-detail-header")
        .w_full()
        .gap(6.0)
        .center_y()
        .child(back_btn)
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(1.0)
                .child(
                    text(subject)
                        .font(TextStyle::new(11.5, 640.0))
                        .color(palette.text_primary)
                        .truncate(),
                )
                .child(
                    text(sub_line)
                        .font(TextStyle::new(10.5, 460.0))
                        .color(palette.text_muted)
                        .truncate(),
                ),
        )
        .child(popout_btn)
}

fn render_detail_links(
    links: &[(String, String)],
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    let mut row_el = row().key("island-mail-detail-links").w_full().gap(6.0).wrap();
    let open_link_default = loc4(locale, "打开链接", "開啟連結", "開啟連結", "Open Link");
    let open_ext_prefix = loc4(locale, "打开外链", "開啟外連", "開啟連結", "Open");
    for (idx, (label, url)) in links.iter().take(MAX_DETAIL_LINKS).enumerate() {
        let link_label = if label.trim().is_empty() {
            open_link_default.to_owned()
        } else {
            label.trim().to_owned()
        };
        let target_url = url.clone();
        row_el = row_el.child(
            row()
                .key(format!("island-mail-link-{idx}"))
                .role("link")
                .label(format!("{open_ext_prefix} {link_label}"))
                .px(5.0)
                .py(2.0)
                .gap(3.0)
                .radius(6.0)
                .hover(palette.pill_button_bg)
                .center_y()
                .hit()
                .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
                    dispatch_mail(state, tx, MailAction::OpenLink(target_url.clone()));
                })
                .child(icon(&MacIcon::ARROW_UP_RIGHT, 10.5).color(palette.accent_mail))
                .child(
                    text(link_label)
                        .font(TextStyle::new(10.5, 560.0))
                        .color(palette.accent_mail)
                        .truncate(),
                ),
        );
    }
    row_el
}

fn render_mail_detail_view(detail: &MailDetail, locale: UiLocale, palette: &IslandPalette) -> El {
    let mut body_col = col()
        .key("island-mail-detail-body-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(4.0)
        .gap(4.0)
        .scroll(ScrollSpec::default());
    if detail.paragraphs.is_empty() {
        body_col = body_col.child(
            text(loc4(
                locale,
                "暂无可显示的安全正文内容",
                "尚無可顯示的安全正文內容",
                "暫無可顯示的安全正文內容",
                "No safe text content available",
            ))
            .font(TextStyle::new(11.0, 460.0))
            .color(palette.text_muted),
        );
    } else {
        for (idx, para) in detail.paragraphs.iter().take(MAX_DETAIL_PARAGRAPHS).enumerate() {
            body_col = body_col.child(
                text(para.clone())
                    .key(format!("island-mail-detail-p-{idx}"))
                    .font(TextStyle::new(11.0, 460.0))
                    .color(palette.text_secondary)
                    .wrap(),
            );
        }
    }

    let mut view = col()
        .key("island-mail-detail-card")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .py(2.0)
        .gap(5.0)
        .child(render_detail_header(detail, locale, palette))
        .child(el().w_full().h(0.75).fill(palette.divider))
        .child(body_col);

    if !detail.links.is_empty() {
        view = view.child(render_detail_links(&detail.links, locale, palette));
    }
    view
}

fn render_mail_row_actions(
    idx: usize,
    msg: &MailSummary,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    let toggle_id = msg.mail_id.clone();
    let trash_id = msg.mail_id.clone();
    let is_trash = msg.in_trash;
    let toggle_btn = el()
        .key(format!("island-mail-toggle-read-{idx}"))
        .role("button")
        .label(if msg.unread {
            loc4(locale, "标为已读", "標示為已讀", "標為已讀", "Mark Read")
        } else {
            loc4(locale, "标为未读", "標示為未讀", "標為未讀", "Mark Unread")
        })
        .size(20.0, 20.0)
        .radius(6.0)
        .hover(palette.pill_button_bg)
        .center()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_mail(state, tx, MailAction::ToggleRead(toggle_id.clone()));
        })
        .child(
            icon(
                if msg.unread { &MacIcon::CHECKMARK } else { &MacIcon::MAIL_ENVELOPE },
                11.0,
            )
            .color(if msg.unread { palette.accent_mail } else { palette.text_muted }),
        );
    let trash_btn = el()
        .key(format!("island-mail-trash-op-{idx}"))
        .role("button")
        .label(if is_trash {
            loc4(locale, "从回收站恢复", "從垃圾桶還原", "從垃圾桶還原", "Restore from Trash")
        } else {
            loc4(locale, "移入回收站", "移至垃圾桶", "移至垃圾桶", "Move to Trash")
        })
        .size(20.0, 20.0)
        .radius(6.0)
        .hover(if is_trash {
            palette.accent_mail.alpha(0.20)
        } else {
            palette.accent_danger.alpha(0.20)
        })
        .center()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            let act = if is_trash {
                MailAction::RestoreFromTrash(trash_id.clone())
            } else {
                MailAction::MoveToTrash(trash_id.clone())
            };
            dispatch_mail(state, tx, act);
        })
        .child(
            icon(
                if is_trash { &MacIcon::ARROW_COUNTERCLOCKWISE } else { &MacIcon::TRASH },
                11.0,
            )
            .color(if is_trash { palette.accent_mail } else { palette.text_muted }),
        );
    row().gap(3.0).center_y().child(toggle_btn).child(trash_btn)
}

fn render_mail_row(
    idx: usize,
    msg: &MailSummary,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    let open_id = msg.mail_id.clone();
    let sender = if msg.sender.trim().is_empty() {
        loc4(locale, "未知发件人", "未知寄件者", "未知寄件人", "Unknown Sender").to_owned()
    } else {
        msg.sender.trim().to_owned()
    };
    let subject = if msg.subject.trim().is_empty() {
        loc4(locale, "(无主题)", "(無主旨)", "(無主題)", "(No Subject)").to_owned()
    } else {
        msg.subject.trim().to_owned()
    };
    let dot = if msg.unread {
        el().size(5.5, 5.5).radius(2.75).fill(palette.accent_mail)
    } else {
        el().size(5.5, 5.5)
    };
    let read_prefix = loc4(locale, "阅读邮件", "閱讀郵件", "閱讀電郵", "Read mail");

    let mut open_area = row()
        .key(format!("island-mail-open-{idx}"))
        .role("button")
        .label(format!("{read_prefix} {subject}"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(6.0)
        .px(4.0)
        .py(2.0)
        .radius(6.0)
        .hover(palette.card_subtle_bg)
        .center_y()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_mail(state, tx, MailAction::OpenMessage(open_id.clone()));
        })
        .child(dot)
        .child(
            text(sender)
                .font(TextStyle::new(11.0, if msg.unread { 660.0 } else { 520.0 }))
                .color(palette.text_primary)
                .max_w(110.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        )
        .child(
            text(subject)
                .font(TextStyle::new(11.0, if msg.unread { 540.0 } else { 450.0 }))
                .color(if msg.unread { palette.text_secondary } else { palette.text_muted })
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        );
    if msg.otp_code.is_some() {
        open_area = open_area.child(
            text("OTP")
                .font(TextStyle::new(10.0, 660.0))
                .color(palette.accent_otp),
        );
    }

    row()
        .key(format!("island-mail-row-{idx}"))
        .w_full()
        .px(6.0)
        .py(3.5)
        .gap(5.0)
        .radius(7.0)
        .hover(palette.card_subtle_bg)
        .center_y()
        .child(open_area)
        .child(render_mail_row_actions(idx, msg, locale, palette))
}

fn render_mail_list_view(snap: &MailSnapshot, locale: UiLocale, palette: &IslandPalette) -> El {
    if snap.messages.is_empty() {
        let empty_text = if snap.connected_accounts == 0 {
            loc4(
                locale,
                "尚未配置邮箱账号，可在设置中接入 IMAP",
                "尚未設定信箱帳號，可在設定中接入 IMAP",
                "尚未設定電郵帳戶，可在設定中接入 IMAP",
                "No IMAP accounts yet — configure in Settings",
            )
        } else {
            match snap.filter {
                MailFilterMode::All => {
                    loc4(locale, "收件箱暂无邮件", "收件匣尚無郵件", "收件箱暫無電郵", "Inbox is empty")
                }
                MailFilterMode::Unread => {
                    loc4(locale, "当前没有未读邮件", "目前沒有未讀郵件", "目前沒有未讀電郵", "No unread messages")
                }
                MailFilterMode::Trash => {
                    loc4(locale, "回收站为空", "垃圾桶為空", "垃圾桶為空", "Trash is empty")
                }
            }
        };
        return col()
            .key("island-mail-empty")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .py(12.0)
            .gap(5.0)
            .center()
            .child(icon(&MacIcon::MAIL_ENVELOPE, 18.0).color(palette.text_muted))
            .child(
                text(empty_text)
                    .font(TextStyle::new(11.5, 560.0))
                    .color(palette.text_muted),
            );
    }

    let max_rows = if snap.active_otp.is_some() {
        MAX_MAIL_ROWS_WITH_OTP
    } else {
        MAX_MAIL_ROWS_NO_OTP
    };
    let mut list = col().key("island-mail-list").w_full().gap(2.0);
    for (idx, msg) in snap.messages.iter().take(max_rows).enumerate() {
        if idx > 0 {
            list = list.child(el().w_full().h(0.5).fill(palette.divider.alpha(0.55)));
        }
        list = list.child(render_mail_row(idx, msg, locale, palette));
    }
    col()
        .key("island-mail-list-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(list)
}

/// Renders the NanoIsland v2 Mail & OTP Verification Code page.
pub fn render_mail_otp_page(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let snap = &s.hub.mail;
    let locale = s.locale;
    let mut root = col()
        .key("island-page-mail-otp")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(5.0);
    if let Some(otp) = snap.active_otp.as_ref() {
        root = root.child(render_otp_strip(otp, locale, palette));
    }
    let body = if let Some(detail) = snap.selected_detail.as_ref() {
        render_mail_detail_view(detail, locale, palette)
    } else {
        render_mail_list_view(snap, locale, palette)
    };
    root.child(render_filter_bar(snap, locale, palette)).child(body)
}
