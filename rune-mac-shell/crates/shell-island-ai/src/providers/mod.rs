//! Provider quota adapters grouped by connection strategy:
//! - [`local_clients`]: strictly read-only local client caches and encrypted session queries.
//! - [`api_billing`]: API-key balance & coding plan billing endpoints over `ureq`.
//! - [`relay`]: One API / New API / Sub2API & custom declarative JSON Path relays with SSRF guard.

pub mod api_billing;
pub mod local_clients;
pub mod relay;

pub use api_billing::{
    DeepSeekAdapter, GlmCodingPlanAdapter, MiniMaxCodingPlanAdapter, OpenCodeGoAdapter,
};
pub use local_clients::{
    AntigravityAdapter, ClaudeAdapter, CodexAdapter, DoubaoAdapter, GeminiAdapter, GrokBotAdapter,
    KimiAdapter, KiroAdapter, WorkBuddyAdapter,
};
pub use relay::{
    ParsedRelayQuota, RelayCustomAdapter, RelayDialect, RelayUrlPolicy, detect_relay_dialect,
    extract_json_f64, extract_json_path, is_blocked_ip, parse_relay_response, validate_relay_url,
};
