//! NanoIsland v2 Page 2: Multi-Account IMAP Mail & OTP Verification Code Hub.
//!
//! Pure declarative Rune UI aligned with `shell-island-core::mail` snapshots and actions,
//! featuring an auto-masking OTP highlight card, unread/trash filtering, and a safe detail reader.

use std::time::Duration;

use macos_kit::MacTextStyleExt;
use macos_kit::icons::MacIcon;
use rune::{Color, El, Icon, TextStyle, Tx, col, el, icon, row, spacer, text};
use shell_island_core::{
    IslandAction, MailAction, MailDetail, MailFilterMode, MailSnapshot, MailSummary, OtpCard,
};

use crate::colors::IslandPalette;
use crate::island::state::NanoIslandState;

const MAX_MAIL_ROWS_WITH_OTP: usize = 3;
const MAX_MAIL_ROWS_NO_OTP: usize = 4;
const MAX_DETAIL_PARAGRAPHS: usize = 3;
const MAX_DETAIL_LINKS: usize = 3;

fn dispatch_mail(state: &mut NanoIslandState, tx: &mut Tx, action: MailAction) {
    state.dispatch_hub_action(IslandAction::Mail(action));
    tx.wake_after(Duration::ZERO);
}

fn render_otp_controls(otp: &OtpCard, palette: &IslandPalette) -> El {
    if otp.masked {
        let reveal_id = otp.mail_id.clone();
        return row()
            .gap(6.0)
            .center_y()
            .child(
                text("••••••")
                    .font(TextStyle::new(16.0, 720.0).mono().tabular_nums())
                    .color(palette.text_primary),
            )
            .child(
                row()
                    .key("island-mail-otp-reveal")
                    .role("button")
                    .label("查看验证码")
                    .px(8.0)
                    .py(4.0)
                    .gap(4.0)
                    .radius(8.0)
                    .fill(palette.accent_otp.alpha(0.24))
                    .hover(palette.accent_otp.alpha(0.36))
                    .center_y()
                    .hit()
                    .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
                        dispatch_mail(state, tx, MailAction::RevealOtp(reveal_id.clone()));
                    })
                    .child(icon(&MacIcon::EYE, 11.5).color(palette.accent_otp))
                    .child(
                        text("查看")
                            .font(TextStyle::new(11.0, 620.0))
                            .color(palette.text_primary),
                    ),
            );
    }

    let copy_code = otp.code.clone();
    row()
        .gap(6.0)
        .center_y()
        .child(
            row()
                .key("island-mail-otp-copy")
                .role("button")
                .label(format!("点击复制验证码 {}", otp.code))
                .px(8.0)
                .py(3.5)
                .gap(6.0)
                .radius(8.0)
                .fill(palette.accent_otp.alpha(0.22))
                .hover(palette.accent_otp.alpha(0.34))
                .center_y()
                .hit()
                .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
                    dispatch_mail(state, tx, MailAction::CopyOtp(copy_code.clone()));
                })
                .child(
                    text(otp.code.clone())
                        .font(TextStyle::new(16.0, 740.0).mono().tabular_nums())
                        .color(palette.accent_otp),
                )
                .child(icon(&MacIcon::COPY_DOC, 12.0).color(palette.text_primary))
                .child(
                    text("点击复制")
                        .font(TextStyle::new(10.5, 600.0))
                        .color(palette.text_primary),
                ),
        )
        .child(
            el().px(5.0).py(2.0).radius(6.0).fill(palette.pill_button_bg).child(
                text(format!("{}s", otp.auto_hide_remaining_secs))
                    .font(TextStyle::new(10.5, 560.0).tabular_nums())
                    .color(palette.text_muted),
            ),
        )
}

fn render_otp_card(otp: &OtpCard, palette: &IslandPalette) -> El {
    let source_title = match (otp.sender.trim().is_empty(), otp.subject.trim().is_empty()) {
        (false, false) => format!("{} · {}", otp.sender.trim(), otp.subject.trim()),
        (false, true) => otp.sender.trim().to_owned(),
        (true, false) => otp.subject.trim().to_owned(),
        (true, true) => "安全验证码".to_owned(),
    };
    let left_meta = row()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(8.0)
        .center_y()
        .child(
            el().size(28.0, 28.0)
                .radius(9.0)
                .fill(palette.accent_otp.alpha(0.22))
                .center()
                .child(icon(&MacIcon::KEY_OTP, 15.0).color(palette.accent_otp)),
        )
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(1.5)
                .child(
                    text("验证码提醒")
                        .font(TextStyle::new(10.5, 620.0))
                        .color(palette.accent_otp),
                )
                .child(
                    text(source_title)
                        .font(TextStyle::new(11.0, 520.0))
                        .color(palette.text_secondary)
                        .truncate(),
                ),
        );

    row()
        .key("island-mail-otp-card")
        .w_full()
        .px(10.0)
        .py(7.0)
        .gap(8.0)
        .radius(12.0)
        .continuous_corners()
        .fill(palette.accent_otp.alpha(0.13))
        .border(1.0, palette.accent_otp.alpha(0.42))
        .center_y()
        .child(left_meta)
        .child(render_otp_controls(otp, palette))
}

fn render_filter_chip(
    key: &'static str,
    label: String,
    active: bool,
    mode: MailFilterMode,
    palette: &IslandPalette,
) -> El {
    let bg = if active { palette.chip_active_bg } else { palette.card_subtle_bg };
    let fg = if active { palette.text_primary } else { palette.text_secondary };
    el().key(key)
        .role("tab")
        .label(label.clone())
        .px(8.0)
        .py(3.5)
        .radius(8.0)
        .fill(bg)
        .hover(palette.pill_button_hover)
        .center()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_mail(state, tx, MailAction::SetFilter(mode));
        })
        .child(
            text(label)
                .font(TextStyle::new(11.0, if active { 640.0 } else { 500.0 }).tabular_nums())
                .color(fg),
        )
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
        .px(7.0)
        .py(3.5)
        .gap(4.0)
        .radius(8.0)
        .fill(palette.pill_button_bg)
        .hover(palette.pill_button_hover)
        .center_y()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_mail(state, tx, action.clone());
        })
        .child(icon(glyph, 11.5).color(tint))
        .child(
            text(label)
                .font(TextStyle::new(10.5, 560.0))
                .color(palette.text_secondary),
        )
}

fn render_filter_bar(snap: &MailSnapshot, palette: &IslandPalette) -> El {
    row()
        .key("island-mail-filter-bar")
        .w_full()
        .gap(5.0)
        .center_y()
        .child(render_filter_chip(
            "island-mail-filter-all",
            "全部".to_owned(),
            snap.filter == MailFilterMode::All,
            MailFilterMode::All,
            palette,
        ))
        .child(render_filter_chip(
            "island-mail-filter-unread",
            format!("未读 ({})", snap.unread_count),
            snap.filter == MailFilterMode::Unread,
            MailFilterMode::Unread,
            palette,
        ))
        .child(render_filter_chip(
            "island-mail-filter-trash",
            "回收站".to_owned(),
            snap.filter == MailFilterMode::Trash,
            MailFilterMode::Trash,
            palette,
        ))
        .child(spacer())
        .child(render_toolbar_btn(
            "island-mail-mark-all-read",
            "全部已读",
            &MacIcon::CHECKMARK_CIRCLE,
            palette.accent_mail,
            palette,
            MailAction::MarkAllRead,
        ))
        .child(render_toolbar_btn(
            "island-mail-refresh",
            "刷新",
            &MacIcon::REFRESH,
            palette.text_secondary,
            palette,
            MailAction::RefreshAll,
        ))
}

fn render_detail_header(detail: &MailDetail, palette: &IslandPalette) -> El {
    let full_id = detail.mail_id.clone();
    let subject = if detail.subject.trim().is_empty() {
        "(无主题)".to_owned()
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
        "返回",
        &MacIcon::CHEVRON_LEFT,
        palette.text_secondary,
        palette,
        MailAction::CloseDetail,
    );
    let popout_btn = row()
        .key("island-mail-detail-popout")
        .role("button")
        .label("打开独立全文窗")
        .px(7.0)
        .py(3.5)
        .gap(4.0)
        .radius(8.0)
        .fill(palette.accent_mail.alpha(0.18))
        .hover(palette.accent_mail.alpha(0.30))
        .center_y()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_mail(state, tx, MailAction::OpenFullReaderWindow(full_id.clone()));
        })
        .child(icon(&MacIcon::DETACH_FLOAT, 11.0).color(palette.accent_mail))
        .child(
            text("独立全文窗")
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

fn render_detail_links(links: &[(String, String)], palette: &IslandPalette) -> El {
    let mut row_el = row().key("island-mail-detail-links").w_full().gap(5.0).wrap();
    for (idx, (label, url)) in links.iter().take(MAX_DETAIL_LINKS).enumerate() {
        let link_label = if label.trim().is_empty() {
            "打开链接".to_owned()
        } else {
            label.trim().to_owned()
        };
        let target_url = url.clone();
        row_el = row_el.child(
            row()
                .key(format!("island-mail-link-{idx}"))
                .role("link")
                .label(format!("打开外链 {link_label}"))
                .px(7.0)
                .py(2.5)
                .gap(3.5)
                .radius(7.0)
                .fill(palette.pill_button_bg)
                .hover(palette.pill_button_hover)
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

fn render_mail_detail_view(detail: &MailDetail, palette: &IslandPalette) -> El {
    let mut body_col = col().w_full().grow(1.0).gap(4.0);
    if detail.paragraphs.is_empty() {
        body_col = body_col.child(
            text("暂无可显示的安全正文内容")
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

    let mut card = col()
        .key("island-mail-detail-card")
        .w_full()
        .grow(1.0)
        .padding(8.0)
        .gap(6.0)
        .radius(11.0)
        .continuous_corners()
        .fill(palette.card_subtle_bg)
        .border(0.75, palette.surface_border)
        .child(render_detail_header(detail, palette))
        .child(el().w_full().h(1.0).fill(palette.divider))
        .child(body_col);

    if !detail.links.is_empty() {
        card = card.child(render_detail_links(&detail.links, palette));
    }
    card
}

fn render_mail_row_actions(idx: usize, msg: &MailSummary, palette: &IslandPalette) -> El {
    let toggle_id = msg.mail_id.clone();
    let trash_id = msg.mail_id.clone();
    let is_trash = msg.in_trash;
    let toggle_btn = el()
        .key(format!("island-mail-toggle-read-{idx}"))
        .role("button")
        .label(if msg.unread { "标为已读" } else { "标为未读" })
        .size(20.0, 20.0)
        .radius(6.0)
        .fill(palette.pill_button_bg)
        .hover(palette.pill_button_hover)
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
        .label(if is_trash { "从回收站恢复" } else { "移入回收站" })
        .size(20.0, 20.0)
        .radius(6.0)
        .fill(palette.pill_button_bg)
        .hover(if is_trash {
            palette.accent_mail.alpha(0.22)
        } else {
            palette.accent_danger.alpha(0.22)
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
    row().gap(4.0).center_y().child(toggle_btn).child(trash_btn)
}

fn render_mail_row(idx: usize, msg: &MailSummary, palette: &IslandPalette) -> El {
    let open_id = msg.mail_id.clone();
    let sender = if msg.sender.trim().is_empty() {
        "未知发件人".to_owned()
    } else {
        msg.sender.trim().to_owned()
    };
    let subject = if msg.subject.trim().is_empty() {
        "(无主题)".to_owned()
    } else {
        msg.subject.trim().to_owned()
    };
    let dot = if msg.unread {
        el().size(6.0, 6.0).radius(3.0).fill(palette.accent_mail)
    } else {
        el().size(6.0, 6.0)
    };

    let mut open_area = row()
        .key(format!("island-mail-open-{idx}"))
        .role("button")
        .label(format!("阅读邮件 {subject}"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(6.0)
        .px(4.0)
        .py(2.0)
        .radius(6.0)
        .hover(palette.pill_button_bg)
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
                .truncate(),
        )
        .child(
            text(subject)
                .font(TextStyle::new(11.0, if msg.unread { 560.0 } else { 460.0 }))
                .color(if msg.unread { palette.text_secondary } else { palette.text_muted })
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        );
    if msg.otp_code.is_some() {
        open_area = open_area.child(
            el().px(4.5).py(1.0).radius(5.0).fill(palette.accent_otp.alpha(0.20)).child(
                text("OTP")
                    .font(TextStyle::new(10.5, 640.0))
                    .color(palette.accent_otp),
            ),
        );
    }

    row()
        .key(format!("island-mail-row-{idx}"))
        .w_full()
        .px(5.0)
        .py(3.5)
        .gap(4.0)
        .radius(9.0)
        .fill(palette.card_subtle_bg)
        .border(0.75, palette.surface_border.alpha(0.65))
        .center_y()
        .child(open_area)
        .child(render_mail_row_actions(idx, msg, palette))
}

fn render_mail_list_view(snap: &MailSnapshot, palette: &IslandPalette) -> El {
    if snap.messages.is_empty() {
        let empty_text = if snap.connected_accounts == 0 {
            "尚未配置邮箱账号，可在设置中接入 IMAP"
        } else {
            match snap.filter {
                MailFilterMode::All => "收件箱暂无邮件",
                MailFilterMode::Unread => "当前没有未读邮件",
                MailFilterMode::Trash => "回收站为空",
            }
        };
        return col()
            .key("island-mail-empty")
            .w_full()
            .grow(1.0)
            .padding(12.0)
            .gap(5.0)
            .radius(12.0)
            .continuous_corners()
            .fill(palette.card_subtle_bg)
            .border(0.75, palette.surface_border)
            .center()
            .child(icon(&MacIcon::MAIL_ENVELOPE, 18.0).color(palette.text_muted))
            .child(
                text(empty_text)
                    .font(TextStyle::new(11.5, 580.0))
                    .color(palette.text_secondary),
            );
    }

    let max_rows = if snap.active_otp.is_some() {
        MAX_MAIL_ROWS_WITH_OTP
    } else {
        MAX_MAIL_ROWS_NO_OTP
    };
    let mut list = col().key("island-mail-list").w_full().grow(1.0).gap(4.0);
    for (idx, msg) in snap.messages.iter().take(max_rows).enumerate() {
        list = list.child(render_mail_row(idx, msg, palette));
    }
    list
}

/// Renders the NanoIsland v2 Mail & OTP Verification Code page.
pub fn render_mail_otp_page(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let snap = &s.hub.mail;
    let mut root = col().key("island-page-mail-otp").w_full().grow(1.0).gap(6.0);
    if let Some(otp) = snap.active_otp.as_ref() {
        root = root.child(render_otp_card(otp, palette));
    }
    let body = if let Some(detail) = snap.selected_detail.as_ref() {
        render_mail_detail_view(detail, palette)
    } else {
        render_mail_list_view(snap, palette)
    };
    root.child(render_filter_bar(snap, palette)).child(body)
}
