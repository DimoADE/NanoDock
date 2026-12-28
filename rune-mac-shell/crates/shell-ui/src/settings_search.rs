//! Search the currently available controls, including app-specific rows and subpages.
//!
//! Uses a per-locale lazy page-name cache, a normalized lowercase entry index keyed by
//! `(locale, pages_fingerprint)`, and a last-query result cache (`Arc<[SearchMatch]>`) so
//! view rebuilds never re-lowercase or re-scan all settings rows redundantly.
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock};

use super::*;
use rune::{TextEdit, TextStyle, icon, row, text};

pub(super) type SearchMatch = (usize, usize, Arc<str>);

struct IndexedSearchEntry {
    page: usize,
    index: usize,
    title: Arc<str>,
    haystack_lower: Box<str>,
}

struct NormalizedIndexCache {
    locale: UiLocale,
    fingerprint: u64,
    entries: Arc<[IndexedSearchEntry]>,
}

struct LastSearchResultCache {
    locale: UiLocale,
    fingerprint: u64,
    query: String,
    matches: Arc<[SearchMatch]>,
}

#[inline]
const fn locale_slot(locale: UiLocale) -> usize {
    match locale {
        UiLocale::ZhCn => 0,
        UiLocale::ZhTw => 1,
        UiLocale::ZhHk => 2,
        UiLocale::EnUs => 3,
    }
}

fn cached_page_names_lower(locale: UiLocale) -> &'static [Box<str>] {
    static PAGE_NAMES_LOWER: [OnceLock<Box<[Box<str>]>>; 4] = [
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
        OnceLock::new(),
    ];
    PAGE_NAMES_LOWER[locale_slot(locale)]
        .get_or_init(|| {
            (0..PAGES.len())
                .map(|page| page_name(page, locale).to_lowercase().into_boxed_str())
                .collect::<Vec<_>>()
                .into_boxed_slice()
        })
        .as_ref()
}

fn normalized_index_cache() -> &'static Mutex<Option<NormalizedIndexCache>> {
    static CACHE: OnceLock<Mutex<Option<NormalizedIndexCache>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

fn last_result_cache() -> &'static Mutex<Option<LastSearchResultCache>> {
    static CACHE: OnceLock<Mutex<Option<LastSearchResultCache>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

fn pages_fingerprint(locale: UiLocale, pages: &[Vec<(Label, Control)>]) -> u64 {
    let mut h = DefaultHasher::new();
    locale_slot(locale).hash(&mut h);
    pages.len().hash(&mut h);
    for rows in pages {
        rows.len().hash(&mut h);
        for (label, control) in rows {
            (*label as u16).hash(&mut h);
            std::mem::discriminant(control).hash(&mut h);
            match control {
                Control::Section => {}
                Control::MenuEntry { entry, .. } => entry.title.hash(&mut h),
                Control::TrayIcon(_, title, _)
                | Control::DockApp { title, .. }
                | Control::Accessory(_, title, _)
                | Control::Excluded(title) => title.hash(&mut h),
                Control::ProcessRule {
                    process_name,
                    action_summary,
                    ..
                } => {
                    process_name.hash(&mut h);
                    action_summary.hash(&mut h);
                }
                Control::ShieldApp {
                    title,
                    subtitle,
                    exe_name,
                    auto_detected,
                } => {
                    title.hash(&mut h);
                    subtitle.hash(&mut h);
                    exe_name.hash(&mut h);
                    auto_detected.hash(&mut h);
                }
                Control::RadialOption(data) => data.title.hash(&mut h),
                Control::Choice(_, choices) => choices.hash(&mut h),
                Control::ChoiceOwned(_, choices) => choices.hash(&mut h),
                Control::ShortcutBinding(data) => data.keycaps.hash(&mut h),
                Control::Detail(detail) => detail.hash(&mut h),
                _ => {}
            }
        }
    }
    h.finish()
}

fn build_normalized_index(
    locale: UiLocale,
    pages: &[Vec<(Label, Control)>],
) -> Arc<[IndexedSearchEntry]> {
    let page_names_lower = cached_page_names_lower(locale);
    let mut entries = Vec::new();
    for (page, rows) in pages.iter().enumerate() {
        let page_lower = page_names_lower
            .get(page)
            .map(Box::as_ref)
            .unwrap_or_default();
        for (index, (label, control)) in rows.iter().enumerate() {
            let title: &str = match control {
                Control::Section => continue,
                Control::MenuEntry { entry, .. } => entry.title,
                Control::TrayIcon(_, title, _)
                | Control::DockApp { title, .. }
                | Control::Accessory(_, title, _)
                | Control::Excluded(title)
                | Control::ProcessRule {
                    process_name: title,
                    ..
                }
                | Control::ShieldApp { title, .. } => title.as_str(),
                Control::RadialOption(data) => data.title.as_str(),
                _ => label.text(locale),
            };
            let brand_alias = page_brand_alias(page);
            let mut haystack = String::with_capacity(
                page_lower.len() + brand_alias.len() + title.len() + 34,
            );
            haystack.push_str(page_lower);
            if !brand_alias.is_empty() {
                haystack.push(' ');
                haystack.push_str(brand_alias);
            }
            haystack.push(' ');
            haystack.push_str(&title.to_lowercase());
            match control {
                Control::Choice(_, choices) => {
                    for choice in choices {
                        haystack.push(' ');
                        haystack.push_str(&choice.to_lowercase());
                    }
                }
                Control::ChoiceOwned(_, choices) => {
                    for choice in choices {
                        haystack.push(' ');
                        haystack.push_str(&choice.to_lowercase());
                    }
                }
                Control::ShortcutBinding(data) => {
                    for cap in &data.keycaps {
                        haystack.push(' ');
                        haystack.push_str(&cap.to_lowercase());
                    }
                }
                Control::LockedSwitch(_) => {
                    haystack.push(' ');
                    haystack.push_str(&MonitorProtectedBadge.text(locale).to_lowercase());
                }
                Control::Detail(detail) => {
                    haystack.push(' ');
                    haystack.push_str(&detail.to_lowercase());
                }
                Control::ProcessRule { action_summary, .. } => {
                    haystack.push(' ');
                    haystack.push_str(&label.text(locale).to_lowercase());
                    haystack.push(' ');
                    haystack.push_str(&action_summary.to_lowercase());
                }
                Control::ShieldApp {
                    subtitle, exe_name, ..
                } => {
                    haystack.push(' ');
                    haystack.push_str(&subtitle.to_lowercase());
                    haystack.push(' ');
                    haystack.push_str(&exe_name.to_lowercase());
                }
                _ => {}
            }
            entries.push(IndexedSearchEntry {
                page,
                index,
                title: Arc::from(title),
                haystack_lower: haystack.into_boxed_str(),
            });
        }
    }
    Arc::from(entries)
}

fn normalized_index_for(s: &SettingsState, fingerprint: u64) -> Arc<[IndexedSearchEntry]> {
    let locale = s.data.locale;
    {
        let guard = normalized_index_cache()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(cached) = guard.as_ref()
            && cached.locale == locale
            && cached.fingerprint == fingerprint
        {
            return Arc::clone(&cached.entries);
        }
    }
    let entries = build_normalized_index(locale, &s.data.pages);
    let mut guard = normalized_index_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    *guard = Some(NormalizedIndexCache {
        locale,
        fingerprint,
        entries: Arc::clone(&entries),
    });
    entries
}

fn strings(locale: UiLocale) -> (&'static str, &'static str, &'static str) {
    match locale {
        UiLocale::ZhCn => ("搜索设置", "未找到设置项", "清除搜索"),
        UiLocale::ZhTw | UiLocale::ZhHk => ("搜尋設定", "找不到設定項目", "清除搜尋"),
        UiLocale::EnUs => ("Search settings", "No settings found", "Clear search"),
    }
}

pub(super) fn field(s: &SettingsState, theme: &MacTheme) -> El {
    let (hint, _, clear) = strings(s.data.locale);
    let fg = theme.palette().label_primary;
    let mut field = row()
        .w_full()
        .h(28.)
        .px(8.)
        .gap(6.)
        .center_y()
        .radius(8.)
        .fill(fg.alpha(0.075))
        .child(icon(&MacIcon::SEARCH, 13.).color(fg.alpha(0.6)))
        .child(
            rune::text_input(&s.query, TextStyle::new(13., 430.))
                .key("settings-search")
                .label(hint)
                .single_line()
                .grow(1.)
                .shrink()
                .color(fg)
                .placeholder(hint, fg.alpha(0.6))
                .on_edit(|s: &mut SettingsState| &mut s.query)
                .on_input_change(|s: &mut SettingsState, tx| {
                    s.open_list = None;
                    s.search_target = None;
                    tx.scroll_to_instant("settings-sidebar-scroll", 0., 0.);
                })
                .on_submit(|s: &mut SettingsState, tx| {
                    if let Some((page, index, _)) = matches_for(s).first() {
                        reveal(s, tx, *page, *index);
                    }
                }),
        );
    if !s.query.text.is_empty() {
        field = field.child(
            rune::el()
                .key("settings-search-clear")
                .role("button")
                .label(clear)
                .size(16., 16.)
                .radius(8.)
                .center()
                .fill(fg.alpha(0.14))
                .child(icon(&MacIcon::XMARK, 8.).color(fg))
                .on_press(|s: &mut SettingsState, tx: &mut Tx| {
                    s.query = TextEdit::default();
                    tx.scroll_into_view(format!(
                        "settings-tab-{}",
                        parent(s.page).unwrap_or(s.page)
                    ));
                }),
        );
    }
    field
}

pub(super) fn matches_for(s: &SettingsState) -> Arc<[SearchMatch]> {
    let trimmed = s.query.text.trim();
    if trimmed.is_empty() {
        return Arc::from([]);
    }
    let query = trimmed.to_lowercase();
    let locale = s.data.locale;
    let fingerprint = pages_fingerprint(locale, &s.data.pages);

    {
        let guard = last_result_cache()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(cached) = guard.as_ref()
            && cached.locale == locale
            && cached.fingerprint == fingerprint
            && cached.query == query
        {
            return Arc::clone(&cached.matches);
        }
    }

    let index = normalized_index_for(s, fingerprint);
    let words: Vec<&str> = query.split_whitespace().collect();
    let mut hits = Vec::new();
    for entry in index.iter() {
        if words
            .iter()
            .all(|word| entry.haystack_lower.contains(word))
        {
            hits.push((entry.page, entry.index, Arc::clone(&entry.title)));
        }
    }
    let result: Arc<[SearchMatch]> = Arc::from(hits);
    let mut guard = last_result_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    *guard = Some(LastSearchResultCache {
        locale,
        fingerprint,
        query,
        matches: Arc::clone(&result),
    });
    result
}

fn page_brand_alias(page: usize) -> &'static str {
    match page {
        18..=20 => "nanofiles",
        21 | 22 => "nanoshot",
        PAGE_MONITOR_GENERAL | PAGE_MONITOR_GOVERNOR => "nanomonitor",
        PAGE_SEARCH_GENERAL | PAGE_SEARCH_INDEX => "nanosearch",
        PAGE_ARCHIVE_GENERAL | PAGE_ARCHIVE_ASSOCIATION => "nanoarchive",
        PAGE_APPMGR_GENERAL => "nanoappmanager",
        PAGE_ISLAND_GENERAL | PAGE_ISLAND_APPEARANCE | PAGE_ISLAND_ADVANCED => "nanoisland",
        PAGE_DOCK_STAGE_MANAGER => "stagemanager stage manager 台前调度",
        _ => "",
    }
}

pub(super) fn page_name(page: usize, locale: UiLocale) -> String {
    match page {
        1 => format!("{} · {}", Dock.text(locale), Common.text(locale)),
        2 => format!("{} · {}", Menu.text(locale), Common.text(locale)),
        18..=20 => format!("{} · {}", NanoFiles.text(locale), PAGES[page].text(locale)),
        21 | 22 => format!("{} · {}", ShotGroup.text(locale), PAGES[page].text(locale)),
        PAGE_MONITOR_GENERAL | PAGE_MONITOR_GOVERNOR => {
            format!("{} · {}", NanoMonitor.text(locale), PAGES[page].text(locale))
        }
        PAGE_SEARCH_GENERAL | PAGE_SEARCH_INDEX => {
            format!("{} · {}", NanoSearch.text(locale), PAGES[page].text(locale))
        }
        PAGE_ARCHIVE_GENERAL | PAGE_ARCHIVE_ASSOCIATION => {
            format!("{} · {}", NanoArchive.text(locale), PAGES[page].text(locale))
        }
        PAGE_APPMGR_GENERAL => {
            format!(
                "{} · {}",
                NanoAppManager.text(locale),
                PAGES[page].text(locale)
            )
        }
        PAGE_ISLAND_GENERAL | PAGE_ISLAND_APPEARANCE | PAGE_ISLAND_ADVANCED => {
            format!(
                "{} · {}",
                NanoIslandGroup.text(locale),
                PAGES[page].text(locale)
            )
        }
        PAGE_DOCK_STAGE_MANAGER => {
            format!("{} · {}", Dock.text(locale), PAGES[page].text(locale))
        }
        _ => PAGES[page].text(locale).to_owned(),
    }
}

fn reveal(s: &mut SettingsState, tx: &mut Tx, page: usize, index: usize) {
    let label = s.data.pages[page][index].0;
    s.query = TextEdit::default();
    s.navigate(page);
    if s.page != page {
        return;
    }
    s.search_target = Some((page, index));
    tx.scroll_into_view(format!("settings-tab-{}", parent(page).unwrap_or(page)));
    tx.scroll_into_view(format!("settings-{label:?}-{index}"));
}

pub(super) fn results(s: &SettingsState, mut list: El, theme: &MacTheme) -> El {
    let hits = matches_for(s);
    if hits.is_empty() {
        list = list.child(
            text(strings(s.data.locale).1)
                .font(TextStyle::new(13., 440.))
                .color(theme.palette().label_primary.alpha(0.65)),
        );
    }
    for (index, group) in hits.chunk_by(|a, b| a.0 == b.0).enumerate() {
        let page = group[0].0;
        let mut section = MacSidebarSection::new(page_name(page, s.data.locale))
            .key(format!("settings-results-{page}"))
            .first_section(index == 0)
            .reveal_chevron(false);
        for (page_idx, item_idx, title) in group {
            let page = *page_idx;
            let index = *item_idx;
            let mut item = MacSidebarItem::new(format!("settings-hit-{page}-{index}"), title.as_ref())
                .on_select_tx(move |s: &mut SettingsState, tx| reveal(s, tx, page, index));
            if s.first_run_setup_locked && page != PAGE_COMPONENTS {
                item = item.trailing(
                    icon(&MacIcon::LOCK, 11.5).color(theme.palette().label_tertiary),
                );
            }
            section = section.item(item);
        }
        list = list.child(section.build(theme));
    }
    list
}
