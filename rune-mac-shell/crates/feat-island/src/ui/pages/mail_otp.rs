//! NanoIsland v3 Page 7: Multi-Account IMAP Mail & Verification Code (OTP) Hub.
//!
//! Uses Daozai's left-right split layout whenever `mail.otp_enabled && active_otp.is_some()`:
//! left `146 DIP` large green OTP highlight card + right compact scrollable mail list.

use macos_kit::MacTextStyleExt;
use macos_kit::icons::MacIcon;
use rune::{Color, El, Icon, ScrollSpec, TextStyle, TxHandler, col, el, icon, row, spacer, text};
use shell_island_core::{
    IslandAction, MailAction, MailDetail, MailFilterMode, MailSnapshot, MailSummary, OtpCard,
};

use shell_ui::colors::IslandPalette;
use nano_i18n::UiLocale;
use nano_i18n::island::loc4;
use crate::ui::state::NanoIslandState;

use super::{press_hub_action, render_quick_config_cta, wheel_scroll_list};
use crate::ui::model::ISLAND_PAGE_MAIL;

const MAX_MAIL_ROWS: usize = 16;
const MAX_DETAIL_PARAGRAPHS: usize = 16;
const MAX_DETAIL_LINKS: usize = 3;

fn press_mail(action: MailAction) -> TxHandler {
    press_hub_action(IslandAction::Mail(action))
}

fn render_otp_code_block(otp: &OtpCard, green: Color, locale: UiLocale, palette: &IslandPalette) -> El {
    if otp.masked {
        let reveal_lbl = loc4(locale, "查看验证码", "檢視驗證碼", "查看驗證碼", "Reveal OTP");
        return col()
            .key("island-mail-otp-reveal").role("button").label(reveal_lbl)
            .w_full().py(6.0).gap(4.0).radius(8.0).hover(palette.pill_button_bg).center().hit()
            .on_press(press_mail(MailAction::RevealOtp(otp.mail_id.clone())))
            .child(text("••••••").font(TextStyle::new(20.0, 760.0).mono().tabular_nums()).color(green))
            .child(
                row().gap(3.5).center_y()
                    .child(icon(&MacIcon::EYE, 11.0).color(green))
                    .child(text(loc4(locale, "点击查看", "點擊檢視", "點擊查看", "Tap to reveal")).font(TextStyle::new(10.0, 620.0)).color(green)),
            );
    }
    let copy_prefix = loc4(locale, "复制验证码", "複製驗證碼", "複製驗證碼", "Copy OTP");
    col()
        .key("island-mail-otp-copy").role("button").label(format!("{copy_prefix} {}", otp.code))
        .w_full().py(6.0).gap(4.0).radius(8.0).hover(palette.pill_button_bg).center().hit()
        .on_press(press_mail(MailAction::CopyOtp(otp.code.clone())))
        .child(text(otp.code.clone()).font(TextStyle::new(22.0, 780.0).mono().tabular_nums()).color(green).truncate())
        .child(
            row().gap(4.0).center_y()
                .child(icon(&MacIcon::COPY_DOC, 10.5).color(green.alpha(0.85)))
                .child(text(loc4(locale, "一键复制", "一鍵複製", "一鍵複製", "Click to Copy")).font(TextStyle::new(10.0, 620.0)).color(green)),
        )
}

fn render_otp_side_card(otp: &OtpCard, locale: UiLocale, palette: &IslandPalette) -> El {
    let green = palette.accent_im;
    let source = if !otp.sender.trim().is_empty() {
        otp.sender.trim().to_owned()
    } else if !otp.subject.trim().is_empty() {
        otp.subject.trim().to_owned()
    } else {
        loc4(locale, "安全验证", "安全驗證", "安全驗證", "Security").to_owned()
    };
    col()
        .key("island-mail-otp-card")
        .w(144.0).h_full().px(8.0).py(7.0).gap(5.0).radius(10.0)
        .fill(green.alpha(0.11)).border(0.75, green.alpha(0.32))
        .child(
            row().w_full().gap(4.0).center_y()
                .child(icon(&MacIcon::KEY_OTP, 12.0).color(green))
                .child(text(loc4(locale, "验证码", "驗證碼", "驗證碼", "OTP")).font(TextStyle::new(10.5, 660.0)).color(green))
                .child(spacer())
                .child(text(format!("{}s", otp.auto_hide_remaining_secs)).font(TextStyle::new(10.0, 560.0).tabular_nums()).color(palette.text_muted)),
        )
        .child(spacer())
        .child(render_otp_code_block(otp, green, locale, palette))
        .child(spacer())
        .child(text(source).font(TextStyle::new(10.0, 520.0)).color(palette.text_secondary).truncate())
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
        .py(2.0)
        .gap(2.0)
        .radius(6.0)
        .hover(palette.pill_button_bg)
        .center()
        .hit()
        .on_press(press_mail(MailAction::SetFilter(mode)))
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
        .px(5.5)
        .py(2.5)
        .gap(3.5)
        .radius(6.0)
        .hover(palette.pill_button_bg)
        .center_y()
        .hit()
        .on_press(press_mail(action))
        .child(icon(glyph, 11.0).color(tint))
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
            loc4(locale, "全已读", "全已讀", "全已讀", "Read All"),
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
    row()
        .key("island-mail-detail-header")
        .w_full().gap(6.0).center_y()
        .child(render_toolbar_btn("island-mail-detail-back", loc4(locale, "返回", "返回", "返回", "Back"), &MacIcon::CHEVRON_LEFT, palette.text_secondary, palette, MailAction::CloseDetail))
        .child(
            col().grow(1.0).shrink().min_w(0.0).gap(1.0)
                .child(text(subject).font(TextStyle::new(11.5, 640.0)).color(palette.text_primary).truncate())
                .child(text(sub_line).font(TextStyle::new(10.0, 460.0)).color(palette.text_muted).truncate()),
        )
        .child(render_toolbar_btn("island-mail-detail-popout", loc4(locale, "全文窗", "全文窗", "全文窗", "Pop Out"), &MacIcon::DETACH_FLOAT, palette.accent_mail, palette, MailAction::OpenFullReaderWindow(detail.mail_id.clone())))
}

fn render_detail_view(detail: &MailDetail, locale: UiLocale, palette: &IslandPalette) -> El {
    let mut body_col = col()
        .key("island-mail-detail-body-scroll")
        .w_full().grow(1.0).min_h(0.0).px(4.0).gap(4.0)
        .scroll(ScrollSpec::default())
        .hit()
        .on_wheel_handler(wheel_scroll_list("island-mail-detail-body-scroll"));
    if detail.paragraphs.is_empty() {
        body_col = body_col.child(
            text(loc4(locale, "暂无可显示的安全正文内容", "尚無可顯示的安全正文內容", "暫無可顯示的安全正文內容", "No safe text content available"))
                .font(TextStyle::new(11.0, 460.0)).color(palette.text_muted),
        );
    } else {
        for (idx, para) in detail.paragraphs.iter().take(MAX_DETAIL_PARAGRAPHS).enumerate() {
            body_col = body_col.child(
                text(para.clone()).key(format!("island-mail-detail-p-{idx}"))
                    .font(TextStyle::new(11.0, 460.0)).color(palette.text_secondary).wrap(),
            );
        }
    }
    let mut view = col()
        .key("island-mail-detail-card")
        .w_full().grow(1.0).min_h(0.0).gap(5.0)
        .child(render_detail_header(detail, locale, palette))
        .child(el().w_full().h(0.75).fill(palette.divider))
        .child(body_col);
    if !detail.links.is_empty() {
        let mut links_row = row().key("island-mail-detail-links").w_full().gap(6.0).wrap();
        for (idx, (label, url)) in detail.links.iter().take(MAX_DETAIL_LINKS).enumerate() {
            let link_label = if label.trim().is_empty() {
                loc4(locale, "打开链接", "開啟連結", "開啟連結", "Open Link").to_owned()
            } else {
                label.trim().to_owned()
            };
            links_row = links_row.child(
                row().key(format!("island-mail-link-{idx}")).role("link").label(link_label.clone())
                    .px(5.0).py(2.0).gap(3.0).radius(6.0).hover(palette.pill_button_bg).center_y().hit()
                    .on_press(press_mail(MailAction::OpenLink(url.clone())))
                    .child(icon(&MacIcon::ARROW_UP_RIGHT, 10.5).color(palette.accent_mail))
                    .child(text(link_label).font(TextStyle::new(10.5, 560.0)).color(palette.accent_mail).truncate()),
            );
        }
        view = view.child(links_row);
    }
    if let Some(code) = detail.otp_code.as_deref().filter(|c| !c.trim().is_empty()) {
        let green = palette.accent_im;
        let otp_footer = if code == "••••••" {
            let reveal_lbl = loc4(locale, "查看 15 秒", "檢視 15 秒", "查看 15 秒", "Reveal 15s");
            row()
                .key("island-mail-detail-otp-hidden")
                .w_full()
                .px(6.0)
                .py(3.0)
                .gap(6.0)
                .radius(7.0)
                .fill(palette.card_subtle_bg)
                .center_y()
                .child(icon(&MacIcon::EYE, 11.0).color(palette.text_muted))
                .child(
                    text(loc4(
                        locale,
                        "验证码已隐藏（不代表失效）",
                        "驗證碼已隱藏（不代表失效）",
                        "驗證碼已隱藏（不代表失效）",
                        "Code hidden (may still be valid)",
                    ))
                    .font(TextStyle::new(10.0, 500.0))
                    .color(palette.text_muted)
                    .truncate()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0),
                )
                .child(
                    row()
                        .key("island-mail-detail-otp-reveal")
                        .role("button")
                        .label(reveal_lbl)
                        .px(7.0)
                        .py(2.0)
                        .radius(6.0)
                        .fill(green.alpha(0.16))
                        .hover(green.alpha(0.26))
                        .center_y()
                        .hit()
                        .on_press(press_mail(MailAction::RevealOtp(detail.mail_id.clone())))
                        .child(
                            text(reveal_lbl)
                                .font(TextStyle::new(10.0, 620.0))
                                .color(green),
                        ),
                )
        } else {
            let copy_lbl = loc4(locale, "点击复制", "點擊複製", "點擊複製", "Copy");
            row()
                .key("island-mail-detail-otp-visible")
                .role("button")
                .label(format!("{copy_lbl} {code}"))
                .w_full()
                .px(7.0)
                .py(3.5)
                .gap(6.0)
                .radius(7.0)
                .fill(green.alpha(0.13))
                .hover(green.alpha(0.22))
                .border(0.75, green.alpha(0.32))
                .center_y()
                .hit()
                .on_press(press_mail(MailAction::CopyOtp(code.to_owned())))
                .child(icon(&MacIcon::KEY_OTP, 11.5).color(green))
                .child(
                    text(format!(
                        "{} {code}",
                        loc4(locale, "验证码", "驗證碼", "驗證碼", "Code")
                    ))
                    .font(TextStyle::new(11.0, 700.0).mono().tabular_nums())
                    .color(green),
                )
                .child(spacer())
                .child(icon(&MacIcon::COPY_DOC, 10.5).color(green.alpha(0.88)))
                .child(
                    text(copy_lbl)
                        .font(TextStyle::new(10.0, 600.0))
                        .color(green),
                )
        };
        view = view.child(otp_footer);
    }
    view
}

fn render_mail_row_open_area(
    idx: usize,
    msg: &MailSummary,
    compact: bool,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    let sender = if msg.sender.trim().is_empty() {
        loc4(locale, "未知发件人", "未知寄件者", "未知寄件人", "Unknown").to_owned()
    } else {
        msg.sender.trim().to_owned()
    };
    let subject = if msg.subject.trim().is_empty() {
        loc4(locale, "(无主题)", "(無主旨)", "(無主題)", "(No Subject)").to_owned()
    } else {
        msg.subject.trim().to_owned()
    };
    let dot = if msg.unread { el().size(5.0, 5.0).radius(2.5).fill(palette.accent_mail) } else { el().size(5.0, 5.0) };
    let read_prefix = loc4(locale, "阅读邮件", "閱讀郵件", "閱讀電郵", "Read mail");
    let base = row()
        .key(format!("island-mail-open-{idx}")).role("button").label(format!("{read_prefix} {subject}"))
        .grow(1.0).shrink().min_w(0.0).gap(if compact { 5.0 } else { 6.0 })
        .px(if compact { 3.0 } else { 4.0 }).py(2.0).radius(6.0).hover(palette.card_subtle_bg)
        .center_y().hit().on_press(press_mail(MailAction::OpenMessage(msg.mail_id.clone()))).child(dot);
    if compact {
        return base.child(
            col().grow(1.0).shrink().min_w(0.0).gap(1.0)
                .child(text(sender).font(TextStyle::new(10.5, if msg.unread { 660.0 } else { 520.0 })).color(palette.text_primary).truncate())
                .child(text(subject).font(TextStyle::new(10.0, 460.0)).color(palette.text_muted).truncate()),
        );
    }
    let mut r = base
        .child(text(sender).font(TextStyle::new(11.0, if msg.unread { 660.0 } else { 520.0 })).color(palette.text_primary).max_w(108.0).shrink().min_w(0.0).truncate())
        .child(text(subject).font(TextStyle::new(11.0, if msg.unread { 540.0 } else { 450.0 })).color(if msg.unread { palette.text_secondary } else { palette.text_muted }).truncate().grow(1.0).shrink().min_w(0.0));
    if msg.otp_code.is_some() {
        r = r.child(text("OTP").font(TextStyle::new(9.5, 660.0)).color(palette.accent_im));
    }
    r
}

fn render_mail_row_actions(idx: usize, msg: &MailSummary, locale: UiLocale, palette: &IslandPalette) -> El {
    let is_trash = msg.in_trash;
    let toggle_btn = el()
        .key(format!("island-mail-toggle-read-{idx}")).role("button")
        .label(if msg.unread { loc4(locale, "标为已读", "標示為已讀", "標為已讀", "Mark Read") } else { loc4(locale, "标为未读", "標示為未讀", "標為未讀", "Mark Unread") })
        .size(19.0, 19.0).radius(5.0).hover(palette.pill_button_bg).center().hit()
        .on_press(press_mail(MailAction::ToggleRead(msg.mail_id.clone())))
        .child(icon(if msg.unread { &MacIcon::CHECKMARK } else { &MacIcon::MAIL_ENVELOPE }, 10.5).color(if msg.unread { palette.accent_mail } else { palette.text_muted }));
    let trash_btn = el()
        .key(format!("island-mail-trash-op-{idx}")).role("button")
        .label(if is_trash { loc4(locale, "恢复邮件", "還原郵件", "還原電郵", "Restore") } else { loc4(locale, "移入回收站", "移至垃圾桶", "移至垃圾桶", "Move to Trash") })
        .size(19.0, 19.0).radius(5.0).hover(palette.accent_danger.alpha(0.20)).center().hit()
        .on_press(press_mail(if is_trash { MailAction::RestoreFromTrash(msg.mail_id.clone()) } else { MailAction::MoveToTrash(msg.mail_id.clone()) }))
        .child(icon(if is_trash { &MacIcon::ARROW_COUNTERCLOCKWISE } else { &MacIcon::TRASH }, 10.5).color(if is_trash { palette.accent_mail } else { palette.text_muted }));
    row().gap(2.0).center_y().child(toggle_btn).child(trash_btn)
}

fn render_mail_row(
    idx: usize,
    msg: &MailSummary,
    compact: bool,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    row()
        .key(format!("island-mail-row-{idx}"))
        .w_full().px(4.0).py(3.0).gap(4.0).radius(7.0).hover(palette.card_subtle_bg).center_y()
        .child(render_mail_row_open_area(idx, msg, compact, locale, palette))
        .child(render_mail_row_actions(idx, msg, locale, palette))
}

fn render_mail_list_view(
    snap: &MailSnapshot,
    compact: bool,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    if snap.messages.is_empty() {
        let empty_text = if snap.connected_accounts == 0 {
            loc4(
                locale,
                "尚未接入邮箱，请在组件库配置 IMAP",
                "尚未接入信箱，請於組件庫設定 IMAP",
                "尚未接入電郵，請於組件庫設定 IMAP",
                "No IMAP accounts — configure in Widget Library",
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
        let mut empty = col()
            .key("island-mail-empty")
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .min_h(0.0)
            .py(10.0)
            .gap(6.0)
            .center()
            .child(icon(&MacIcon::MAIL_ENVELOPE, 18.0).color(palette.text_muted))
            .child(
                text(empty_text)
                    .font(TextStyle::new(11.0, 540.0))
                    .color(palette.text_muted)
                    .truncate(),
            );
        if snap.connected_accounts == 0 {
            empty = empty.child(render_quick_config_cta(
                "island-mail-setup-btn",
                loc4(locale, "去配置邮箱", "前往設定信箱", "去設定電郵", "Configure Mail"),
                ISLAND_PAGE_MAIL,
                palette.accent_mail,
                palette,
            ));
        }
        return empty;
    }

    let mut list = col().key("island-mail-list").w_full().gap(2.0);
    for (idx, msg) in snap.messages.iter().take(MAX_MAIL_ROWS).enumerate() {
        if idx > 0 {
            list = list.child(el().w_full().h(0.5).fill(palette.divider.alpha(0.55)));
        }
        list = list.child(render_mail_row(idx, msg, compact, locale, palette));
    }
    col()
        .key("island-mail-list-scroll")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .hit()
        .on_wheel_handler(wheel_scroll_list("island-mail-list-scroll"))
        .child(list)
}

/// Renders the dedicated NanoIsland v3 Mail & OTP Verification Code page.
pub fn render_mail_otp_page(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let snap = &s.hub.mail;
    let locale = s.locale;
    // Aligned with Daozai's `visible_mail_code`: only show the split OTP card while the code is
    // actively visible (not masked, remaining > 0, and not browsing Trash). Once auto-hide expires
    // the mail view cleanly restores the full-width list instead of sticking on `•••••• 0s`.
    let body = if let Some(detail) = snap.selected_detail.as_ref() {
        render_detail_view(detail, locale, palette)
    } else if snap.otp_enabled
        && snap.filter != MailFilterMode::Trash
        && let Some(otp) = snap
            .active_otp
            .as_ref()
            .filter(|c| !c.masked && c.auto_hide_remaining_secs > 0)
    {
        row()
            .key("island-mail-otp-split")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .gap(8.0)
            .child(render_otp_side_card(otp, locale, palette))
            .child(el().w(0.75).h_full().fill(palette.divider))
            .child(render_mail_list_view(snap, true, locale, palette))
    } else {
        render_mail_list_view(snap, false, locale, palette)
    };

    col()
        .key("island-page-mail-otp")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(5.0)
        .child(render_filter_bar(snap, locale, palette))
        .child(body)
}
