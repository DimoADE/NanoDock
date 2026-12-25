//! Shared helpers for built-in [`nano_shell_api::IslandCardPlugin`] adapters: atomic revision
//! tracking, JSON action decoding, and compact/expanded declarative Rune card shells.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use nano_i18n::island::{card_label, common_labels};
use nano_shell_api::{IslandCardSnapshot, IslandError, IslandRenderCtx};
use rune::{El, TextStyle, col, row, text};
use serde::de::DeserializeOwned;

/// Creates an initial non-zero monotonic revision counter (`1`) for a plugin adapter.
#[inline]
#[must_use]
pub fn new_revision_counter() -> Arc<AtomicU64> {
    Arc::new(AtomicU64::new(1))
}

/// Atomically increments `revision` and returns the new revision value.
#[inline]
pub fn bump_revision(revision: &AtomicU64) -> u64 {
    revision.fetch_add(1, Ordering::AcqRel).wrapping_add(1)
}

/// Reads the current monotonic `revision`.
#[inline]
#[must_use]
pub fn load_revision(revision: &AtomicU64) -> u64 {
    revision.load(Ordering::Acquire)
}

/// Decodes a JSON-serialized domain action payload into `T`.
pub fn decode_json_action<T: DeserializeOwned>(
    domain: &str,
    payload: &str,
) -> Result<T, IslandError> {
    serde_json::from_str(payload).map_err(|err| {
        IslandError::InvalidAction(format!("invalid {domain} JSON action payload: {err}"))
    })
}

/// Parses an integer payload with a clear [`IslandError::InvalidAction`] diagnostic.
pub fn parse_payload_u8(verb: &str, payload: &str) -> Result<u8, IslandError> {
    payload
        .trim()
        .parse::<u8>()
        .map_err(|err| IslandError::InvalidAction(format!("invalid u8 for `{verb}`: {err}")))
}

/// Parses a `u32` payload with a clear [`IslandError::InvalidAction`] diagnostic.
pub fn parse_payload_u32(verb: &str, payload: &str) -> Result<u32, IslandError> {
    payload
        .trim()
        .parse::<u32>()
        .map_err(|err| IslandError::InvalidAction(format!("invalid u32 for `{verb}`: {err}")))
}

/// Renders a lightweight compact capsule Rune view for a built-in island plugin.
#[must_use]
pub fn render_compact_capsule(
    plugin_key: &str,
    snap: &IslandCardSnapshot,
    ctx: &IslandRenderCtx,
) -> Option<El> {
    if !snap.visible {
        return None;
    }
    let title = if snap.compact_title.trim().is_empty() {
        card_label(ctx.locale, plugin_key)
            .unwrap_or(plugin_key)
            .to_owned()
    } else {
        snap.compact_title.clone()
    };

    let mut line = row()
        .key(format!("island-plugin-compact-{plugin_key}"))
        .gap(6.0)
        .px(8.0)
        .py(4.0)
        .child(text(title).font(TextStyle::new(12.0, 560.0)));

    if let Some(sub) = snap
        .compact_subtitle
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        line = line.child(text(sub.to_owned()).font(TextStyle::new(11.0, 450.0)));
    }

    if let Some(badge) = snap.badge_count.filter(|&c| c > 0) {
        line = line.child(text(format!("{badge}")).font(TextStyle::new(10.0, 620.0)));
    }

    Some(line)
}

/// Renders a lightweight expanded card Rune view for a built-in island plugin.
#[must_use]
pub fn render_expanded_card(
    plugin_key: &str,
    snap: &IslandCardSnapshot,
    ctx: &IslandRenderCtx,
    detail_line: String,
) -> Option<El> {
    let common = common_labels(ctx.locale);
    let header_title = card_label(ctx.locale, plugin_key).unwrap_or(plugin_key);
    let status_label = if snap.active {
        common.active
    } else {
        common.idle
    };

    let body = if detail_line.trim().is_empty() {
        common.empty.to_owned()
    } else {
        detail_line
    };

    Some(
        col()
            .key(format!("island-plugin-expanded-{plugin_key}"))
            .gap(6.0)
            .px(12.0)
            .py(10.0)
            .child(
                row()
                    .gap(8.0)
                    .child(text(header_title).font(TextStyle::new(13.0, 620.0)))
                    .child(text(status_label).font(TextStyle::new(11.0, 480.0))),
            )
            .child(text(body).font(TextStyle::new(11.5, 450.0))),
    )
}
