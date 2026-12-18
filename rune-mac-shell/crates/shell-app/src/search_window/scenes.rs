//! Offline `--snap` scenes for NanoSearch across Light Glass, Dark Glass, Reduce Transparency,
//! Syntax Popover, Quick Look preview, and Tier C Portable upgrade banner states.

use shell_ui::UiLocale;
use shell_ui::search::{NanoSearchState, NanoSearchTier, sample_nanosearch_state};

type SearchScene = (&'static str, fn(&mut NanoSearchState));

/// All `--snap` scenes registered on the standalone `"search"` window.
pub(super) const SCENES: &[SearchScene] = &[
    ("nanosearch", scene_dark),
    ("nanosearch-dark", scene_dark),
    ("nanosearch-light", scene_light),
    ("nanosearch-rt", scene_rt),
    ("nanosearch-rt-light", scene_rt_light),
    ("nanosearch-syntax", scene_syntax_popover),
    ("nanosearch-quicklook", scene_quicklook),
    ("nanosearch-portable", scene_portable_tier),
];

fn apply_sample(s: &mut NanoSearchState, dark: bool, rt: bool) {
    let mut next = sample_nanosearch_state(dark, rt, UiLocale::ZhCn);
    next.callbacks = s.callbacks.clone();
    *s = next;
}

fn scene_dark(s: &mut NanoSearchState) {
    apply_sample(s, true, false);
}

fn scene_light(s: &mut NanoSearchState) {
    apply_sample(s, false, false);
}

fn scene_rt(s: &mut NanoSearchState) {
    apply_sample(s, true, true);
}

fn scene_rt_light(s: &mut NanoSearchState) {
    apply_sample(s, false, true);
}

fn scene_syntax_popover(s: &mut NanoSearchState) {
    apply_sample(s, true, false);
    s.syntax_popover_open = true;
}

fn scene_quicklook(s: &mut NanoSearchState) {
    apply_sample(s, true, false);
    s.quicklook_open = true;
}

fn scene_portable_tier(s: &mut NanoSearchState) {
    apply_sample(s, false, false);
    s.tier = NanoSearchTier::PortableFallback;
    s.volume_count = 1;
    s.total_indexed = 38_420;
    s.inspector_open = false;
}
