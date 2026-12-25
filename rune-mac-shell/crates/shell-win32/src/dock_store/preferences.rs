//! Re-exports pure-data preference schemas from [`nano_config`].

pub use nano_config::files::{
    MAX_CUSTOM_SIDEBAR_GROUPS, MAX_NEW_FILE_TEMPLATES, NanoFilesNewItemTemplate,
    NanoFilesPreferences, NanoFilesSidebarGroup, default_new_file_templates,
};
pub use nano_config::monitor::{NanoMonitorPreferences, ProcessRuleAction, ProcessRuleEntry};
pub use nano_config::preferences::{
    NanoWindowOpenBehavior, Preferences, TrayIslandAvoidanceMode,
};
pub use nano_config::search::{NanoSearchPreferences, default_nanosearch_excluded_patterns};
pub use nano_config::shot::{DEFAULT_NANOSHOT_FILE_NAME_TEMPLATE, NanoShotPreferences};
