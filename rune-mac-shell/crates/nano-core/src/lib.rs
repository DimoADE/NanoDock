#![forbid(unsafe_code)]
#![cfg_attr(not(test), warn(clippy::too_many_lines))]
//! Layer 0 pure-Rust zero-Win32/zero-GPU contracts for NanoDock.

pub mod err_guard;
pub mod format;
pub mod pinyin;
mod pinyin_table;
pub mod render_signals;

pub use err_guard::{lock_or_recover, read_or_recover, write_or_recover};

pub use format::{
    RelativeTimeLocale, format_bytes, format_rate_bps, format_relative_seconds,
    format_relative_time,
};
pub use pinyin::{
    GB2312_BOUNDARIES, cjk_override_pinyin_initial, cjk_pinyin_initial,
    cjk_pinyin_initial_with_context, extract_pinyin_initials, extract_pinyin_initials_string,
    extract_pinyin_with_spans, find_pinyin_match_positions, gb2312_code_to_pinyin_initial,
    has_cjk_ideograph, is_cjk_ideograph, is_word_separator, match_pinyin_byte_spans,
    score_pinyin_fast,
};
pub use render_signals::{
    ANIM_SLOT_DOCK, ANIM_SLOT_GENIE, ANIM_SLOT_ISLAND, ANIM_SLOT_LAUNCHER, ANIM_SLOT_NONE,
    ANIM_SLOT_POPOVER, ANIM_SLOT_RADIAL, ANIM_SLOT_STAGE, ANIM_SLOT_TOAST, AnimationSlot,
    OpticalQualityLevel, RenderRuntimeSignals, RenderSignalsSnapshot,
};
