//! AI Quota account connection & resident-bar configuration sections for the **AI Quota**
//! (`__ai_quota__`) island inside Widget Gallery.

use macos_kit::{MacTheme, containers::MacGroupedForm};
use nano_i18n::UiLocale;
use nano_i18n::island::loc4;
use rune::El;
use shell_island_core::AiProviderKind;
use shell_ui::popover::gallery_island::{AiProviderConnectMode, GalleryIslandAction};
use shell_ui::popover::gallery_window::Gallery;

use super::forms::{
    AccountRowSpec, FIELD_WIDTH_DIP, PresetGridSpec, SecureFieldRowSpec, SegmentedRowSpec,
    TextFieldRowSpec, account_summary_form_row, empty_accounts_custom_row, mac_preset_grid_row,
    mac_secure_field_row, mac_segmented_row, mac_submit_row, mac_switch_row, mac_text_field_row,
    render_feedback_banner,
};
use super::pane::{
    ai_connect_mode, apply_ai_connect_mode, apply_ai_provider_preset, submit_ai_draft,
    toggle_ai_key_revealed,
};

fn render_ai_accounts_section(s: &Gallery, theme: &MacTheme) -> El {
    let locale = s.locale;
    let mut form = MacGroupedForm::new()
        .key("island-ai-accounts-card")
        .header(loc4(
            locale,
            "已接入 AI 账号",
            "已接入 AI 帳號",
            "已接入 AI 帳戶",
            "Connected AI Accounts",
        ))
        .row(mac_switch_row(
            "island-ai-resident-switch",
            loc4(
                locale,
                "常驻栏显示 AI 额度槽",
                "常駐列顯示 AI 額度槽",
                "常駐列顯示 AI 額度槽",
                "Show AI Quota on Resident Bar",
            ),
            None,
            s.island_studio.settings.show_resident_ai,
            theme,
            |g| {
                g.island_studio.settings.show_resident_ai =
                    !g.island_studio.settings.show_resident_ai;
                g.island_studio.mark_draft_changed();
            },
        ));
    if s.island_studio.ai_accounts.is_empty() {
        form = form.custom_row(empty_accounts_custom_row(
            loc4(
                locale,
                "将自动探测本机 Claude / Codex / Antigravity / Kiro 订阅缓存；也可在下方按「本地订阅 / 官方套餐 / 中转站」手动添加。",
                "將自動偵測本機 Claude / Codex / Antigravity / Kiro 訂閱快取；也可在下方依「本機訂閱 / 官方方案 / 中轉站」手動新增。",
                "將自動偵測本機 Claude / Codex / Antigravity / Kiro 訂閱快取；也可在下方依「本機訂閱 / 官方方案 / 中轉站」手動新增。",
                "Local Claude / Codex / Antigravity / Kiro subscriptions are auto-detected; add subscriptions, official plans, or relays below.",
            ),
            theme,
        ));
    } else {
        for (idx, acct) in s.island_studio.ai_accounts.iter().enumerate() {
            let id_del = acct.account_id.clone();
            let title = if acct.label.trim().is_empty() {
                acct.provider.display_name().to_owned()
            } else {
                acct.label.clone()
            };
            let sub = if acct.auto_discovered {
                loc4(locale, "本地自动发现", "本機自動發現", "本機自動發現", "Auto-discovered")
            } else {
                acct.provider.display_name()
            };
            form = form.row(account_summary_form_row(
                AccountRowSpec {
                    key_prefix: "island-ai-acct",
                    idx,
                    title: &title,
                    subtitle: sub,
                    status_text: &acct.status_text,
                    healthy: acct.healthy,
                    sync_label: loc4(locale, "刷新", "重新整理", "重新整理", "Refresh"),
                },
                locale,
                theme,
                |g| g.island_studio.emit_action(GalleryIslandAction::SyncAiNow),
                move |g| {
                    g.island_studio
                        .emit_action(GalleryIslandAction::DeleteAiAccount(id_del.clone()))
                },
            ));
        }
    }
    form.build(theme)
}

fn ai_provider_mode_hint(provider: AiProviderKind, locale: UiLocale) -> &'static str {
    match ai_connect_mode(provider) {
        AiProviderConnectMode::LocalSubscription => match provider {
            AiProviderKind::Antigravity => loc4(
                locale,
                "免填密钥：自动调用本机 Antigravity CLI 或只读状态缓存获取实时额度与重置倒计时。",
                "免填金鑰：自動呼叫本機 Antigravity CLI 或唯讀狀態快取取得即時額度與重置倒數。",
                "免填金鑰：自動呼叫本機 Antigravity CLI 或唯讀狀態快取取得即時額度與重置倒數。",
                "No API key needed: reads local Antigravity CLI status or cache automatically.",
            ),
            AiProviderKind::Kiro => loc4(
                locale,
                "免填密钥：自动只读识别 Kiro 本地登录缓存与套餐/赠送点数明细。",
                "免填金鑰：自動唯讀識別 Kiro 本機登入快取與方案/贈送點數明細。",
                "免填金鑰：自動唯讀識別 Kiro 本機登入快取與方案/贈送點數明細。",
                "No API key needed: reads local Kiro login cache and credit breakdown.",
            ),
            _ => loc4(
                locale,
                "免填密钥与地址：自动只读本机客户端或 CLI 的订阅登录缓存，展示 5 小时/周限额与重置倒计时。",
                "免填金鑰與位址：自動唯讀本機用戶端或 CLI 的訂閱登入快取，顯示 5 小時/週限額與重置倒數。",
                "免填金鑰與位址：自動唯讀本機用戶端或 CLI 的訂閱登入快取，顯示 5 小時/週限額與重置倒數。",
                "No API key or BaseURL needed: reads local desktop/CLI subscription cache automatically.",
            ),
        },
        AiProviderConnectMode::OfficialApiKey => loc4(
            locale,
            "使用官方接口查询套餐余量或账户余额，无需填写 BaseURL；密钥仅通过 Windows 凭据管理器加密保存。",
            "使用官方介面查詢方案餘量或帳戶餘額，無需填寫 BaseURL；金鑰僅透過 Windows 憑證管理員加密儲存。",
            "使用官方介面查詢方案餘量或帳戶餘額，無需填寫 BaseURL；金鑰僅透過 Windows 憑證管理員加密儲存。",
            "Queries the built-in official billing/plan endpoint — no BaseURL needed; key is stored encrypted.",
        ),
        AiProviderConnectMode::CustomRelay => loc4(
            locale,
            "兼容 One API / New API / Sub2API 等中转站余额查询接口，请填写中转站地址与令牌。",
            "相容 One API / New API / Sub2API 等中轉站餘額查詢介面，請填寫中轉站位址與權杖。",
            "相容 One API / New API / Sub2API 等中轉站餘額查詢介面，請填寫中轉站位址與權杖。",
            "Supports One API / New API / Sub2API compatible relay balance endpoints.",
        ),
    }
}

fn render_ai_provider_grid_row(
    mode: AiProviderConnectMode,
    current: AiProviderKind,
    locale: UiLocale,
    theme: &MacTheme,
) -> Option<El> {
    match mode {
        AiProviderConnectMode::LocalSubscription => {
            let sub_providers: [(&'static str, AiProviderKind); 9] = [
                ("Claude", AiProviderKind::Claude),
                ("Codex", AiProviderKind::Codex),
                ("Antigravity", AiProviderKind::Antigravity),
                ("Kiro", AiProviderKind::Kiro),
                ("Gemini", AiProviderKind::Gemini),
                ("Kimi", AiProviderKind::Kimi),
                ("WorkBuddy", AiProviderKind::WorkBuddy),
                (loc4(locale, "豆包", "豆包", "豆包", "Doubao"), AiProviderKind::Doubao),
                ("Grok", AiProviderKind::GrokBot),
            ];
            Some(mac_preset_grid_row(
                PresetGridSpec {
                    key_prefix: "island-ai-provider",
                    title: loc4(locale, "订阅服务", "訂閱服務", "訂閱服務", "Subscription"),
                    options: &sub_providers,
                    current,
                    per_row: 3,
                },
                theme,
                |g, p| apply_ai_provider_preset(&mut g.island_studio.ai_draft, p),
            ))
        }
        AiProviderConnectMode::OfficialApiKey => {
            let official_providers: [(&'static str, AiProviderKind); 4] = [
                ("GLM Coding", AiProviderKind::GlmCodingPlan),
                ("MiniMax Coding", AiProviderKind::MiniMaxCodingPlan),
                ("DeepSeek", AiProviderKind::DeepSeek),
                ("OpenCode Go", AiProviderKind::OpenCodeGo),
            ];
            Some(mac_preset_grid_row(
                PresetGridSpec {
                    key_prefix: "island-ai-provider",
                    title: loc4(
                        locale,
                        "官方服务商",
                        "官方服務商",
                        "官方服務商",
                        "Official Provider",
                    ),
                    options: &official_providers,
                    current,
                    per_row: 2,
                },
                theme,
                |g, p| apply_ai_provider_preset(&mut g.island_studio.ai_draft, p),
            ))
        }
        AiProviderConnectMode::CustomRelay => None,
    }
}

fn ai_label_placeholder(mode: AiProviderConnectMode, locale: UiLocale) -> &'static str {
    match mode {
        AiProviderConnectMode::LocalSubscription => loc4(
            locale,
            "例如：Claude Max 主号",
            "例如：Claude Max 主帳號",
            "例如：Claude Max 主帳戶",
            "e.g. Claude Max",
        ),
        AiProviderConnectMode::OfficialApiKey => loc4(
            locale,
            "例如：GLM Coding 套餐",
            "例如：GLM Coding 方案",
            "例如：GLM Coding 方案",
            "e.g. GLM Coding Plan",
        ),
        AiProviderConnectMode::CustomRelay => loc4(
            locale,
            "例如：主力中转站",
            "例如：主力中轉站",
            "例如：主力中轉站",
            "e.g. Primary Relay",
        ),
    }
}

fn append_ai_credential_rows(
    mut form: MacGroupedForm,
    mode: AiProviderConnectMode,
    draft: &shell_ui::popover::gallery_island::AiAccountDraft,
    locale: UiLocale,
    theme: &MacTheme,
) -> MacGroupedForm {
    if mode == AiProviderConnectMode::CustomRelay {
        form = form.row(mac_text_field_row(
            TextFieldRowSpec {
                key: "island-ai-input-endpoint",
                label: loc4(locale, "中转站 BaseURL", "中轉站 BaseURL", "中轉站 BaseURL", "Relay BaseURL"),
                subtitle: Some("One API / New API / Sub2API"),
                edit: &draft.endpoint_url,
                placeholder: "https://relay.example.com",
                width: FIELD_WIDTH_DIP,
            },
            theme,
            |g| &mut g.island_studio.ai_draft.endpoint_url,
        ));
    }
    if mode != AiProviderConnectMode::LocalSubscription {
        let key_label = if mode == AiProviderConnectMode::OfficialApiKey {
            loc4(locale, "官方 API Key", "官方 API Key", "官方 API Key", "Official API Key")
        } else {
            loc4(locale, "API Key / 令牌", "API Key / 權杖", "API Key / 權杖", "API Key / Token")
        };
        form = form.row(mac_secure_field_row(
            SecureFieldRowSpec {
                key: "island-ai-input-key",
                label: key_label,
                edit: &draft.api_key,
                placeholder: "sk-...",
                revealed: draft.api_key_revealed,
            },
            theme,
            |g| &mut g.island_studio.ai_draft.api_key,
            |g| toggle_ai_key_revealed(&mut g.island_studio.ai_draft),
        ));
    }
    form
}

fn render_ai_connect_section(s: &Gallery, theme: &MacTheme) -> El {
    let draft = &s.island_studio.ai_draft;
    let locale = s.locale;
    let mode = ai_connect_mode(draft.provider);
    let mode_options = [
        (loc4(locale, "本地订阅", "本機訂閱", "本機訂閱", "Subscription"), AiProviderConnectMode::LocalSubscription),
        (loc4(locale, "官方套餐", "官方方案", "官方方案", "Official Plan"), AiProviderConnectMode::OfficialApiKey),
        (loc4(locale, "中转站", "中轉站", "中轉站", "Relay"), AiProviderConnectMode::CustomRelay),
    ];

    let mut form = MacGroupedForm::new()
        .key("island-ai-connect-card")
        .header(loc4(locale, "添加 AI 额度来源", "新增 AI 額度來源", "新增 AI 額度來源", "Add AI Quota Source"))
        .row(mac_segmented_row(
            SegmentedRowSpec {
                key: "island-ai-mode-segment",
                title: loc4(locale, "接入方式", "接入方式", "接入方式", "Source Type"),
                subtitle: None,
                options: &mode_options,
                current: mode,
            },
            theme,
            |g, next_mode| apply_ai_connect_mode(&mut g.island_studio.ai_draft, next_mode),
        ));

    if let Some(grid_row) = render_ai_provider_grid_row(mode, draft.provider, locale, theme) {
        form = form.custom_row(grid_row);
    }

    form = form
        .custom_row(empty_accounts_custom_row(
            ai_provider_mode_hint(draft.provider, locale),
            theme,
        ))
        .row(mac_text_field_row(
            TextFieldRowSpec {
                key: "island-ai-input-label",
                label: loc4(locale, "账号备注名", "帳號備註名", "帳戶備註名", "Account Label"),
                subtitle: None,
                edit: &draft.label,
                placeholder: ai_label_placeholder(mode, locale),
                width: FIELD_WIDTH_DIP,
            },
            theme,
            |g| &mut g.island_studio.ai_draft.label,
        ));
    form = append_ai_credential_rows(form, mode, draft, locale, theme);

    let submit_label = if mode == AiProviderConnectMode::LocalSubscription {
        loc4(locale, "添加并自动探测", "新增並自動偵測", "新增並自動偵測", "Add & Detect")
    } else {
        loc4(locale, "接入并刷新", "接入並重新整理", "接入並重新整理", "Connect & Refresh")
    };

    form.row(mac_switch_row(
        "island-ai-pin-switch",
        loc4(locale, "置顶到常驻胶囊栏", "釘選至常駐膠囊列", "釘選至常駐膠囊列", "Pin to Resident Bar"),
        None,
        draft.pin_on_resident_bar,
        theme,
        |g| {
            g.island_studio.ai_draft.pin_on_resident_bar =
                !g.island_studio.ai_draft.pin_on_resident_bar
        },
    ))
    .custom_row(mac_submit_row(
        "island-ai-submit-btn",
        submit_label,
        theme,
        move |g| {
            submit_ai_draft(&mut g.island_studio, locale);
        },
    ))
    .build(theme)
}

/// Renders all left-pane sections for the **AI Quota** (`__ai_quota__`) island.
pub(super) fn render_ai_quota_config_sections(s: &Gallery, theme: &MacTheme) -> Vec<El> {
    let mut sections = Vec::new();
    if let Some(banner) = render_feedback_banner(s, theme) {
        sections.push(banner);
    }
    sections.push(render_ai_accounts_section(s, theme));
    sections.push(render_ai_connect_section(s, theme));
    sections
}
