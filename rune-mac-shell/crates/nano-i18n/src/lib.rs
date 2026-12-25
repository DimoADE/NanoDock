#![forbid(unsafe_code)]
#![cfg_attr(not(test), warn(clippy::too_many_lines))]
//! Layer 0 pure-Rust four-locale i18n kernel (`zh-CN`, `zh-TW`, `zh-HK`, `en-US`) and
//! structured [`AppUserError`] localization for NanoDock.

mod en_us;
mod error;
mod format;
pub mod island;
mod locale;
mod strings;
mod zh_cn;
mod zh_hk;
mod zh_tw;

pub use en_us::EN_US_STRINGS;
pub use error::AppUserError;
pub use format::{
    format_duration, format_menubar_network_tooltip, format_relative_file_time,
    format_wifi_join_error,
};
pub use locale::{UiLocale, format_localized_clock, loc3, loc4, localized_on_off};
pub use strings::I18nStrings;
pub use zh_cn::ZH_CN_STRINGS;
pub use zh_hk::ZH_HK_STRINGS;
pub use zh_tw::ZH_TW_STRINGS;

#[cfg(test)]
mod tests;
