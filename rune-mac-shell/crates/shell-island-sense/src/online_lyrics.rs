//! Online synchronized lyrics enrichment engine (complementary to NanoDock's local `.lrc`).
//!
//! - Parses standard LRC (`[mm:ss.xx]` / `[mm:ss.xxx]`, multi-timestamp lines, `[offset]`,
//!   and optional translated LRC merging) with O(log N) binary search for playback sync.
//! - Provides bounded in-memory LRU + optional on-disk `.lrc` caching.
//! - Uses pure-Rust `ureq` + `percent-encoding` to query NetEase Cloud Music, QQ Music, Kugou,
//!   and LRCLIB (for Soda Music / generic players), scoring candidates with title/artist
//!   denoising and Live/Remix variant alignment. All network/parse errors degrade silently
//!   without ever blocking the UI thread.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::lyrics_providers::fetch_best_online_lyrics;

const DEFAULT_LRU_CAPACITY: usize = 64;
const MAX_TIMESTAMPS_PER_LINE: usize = 32;
const NEGATIVE_CACHE_TTL: Duration = Duration::from_secs(30 * 60);
const MAX_NEGATIVE_CACHE_ENTRIES: usize = 256;

/// Source music player hint used to prioritize matching online lyrics providers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MusicSourceHint {
    NetEase,
    QqMusic,
    Kugou,
    SodaMusic,
    #[default]
    Generic,
}

impl MusicSourceHint {
    /// Infers a player hint from a GSMTC app id or executable name.
    pub fn from_player_id(app_id: &str) -> Self {
        let low = app_id.trim().to_ascii_lowercase();
        if low.contains("cloudmusic") || low.contains("netease") || low.contains("163") {
            Self::NetEase
        } else if low.contains("qqmusic") {
            Self::QqMusic
        } else if low.contains("kugou") {
            Self::Kugou
        } else if low.contains("soda") || low.contains("qishui") || low.contains("luna") {
            Self::SodaMusic
        } else {
            Self::Generic
        }
    }

    pub const fn provider_tag(self) -> &'static str {
        match self {
            Self::NetEase => "netease",
            Self::QqMusic => "qqmusic",
            Self::Kugou => "kugou",
            Self::SodaMusic => "soda",
            Self::Generic => "generic",
        }
    }
}

/// Multi-line synchronized lyric display window (up to 5 lines centered on `current_line`)
/// with explicit loading and empty-state indicators (never substitutes the track title when
/// lyrics are unavailable).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LyricDisplayWindow {
    pub prev_line: String,
    pub current_line: String,
    pub next_line: String,
    /// Up to 4 preceding non-empty lines in chronological order (typically 2; expands near end).
    #[serde(default)]
    pub prev_lines: Vec<String>,
    /// Up to 4 following non-empty lines in chronological order (typically 2; expands near start).
    #[serde(default)]
    pub next_lines: Vec<String>,
    pub has_lyrics: bool,
    pub loading: bool,
    pub error: Option<String>,
}

/// A single timestamped lyric line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LyricLine {
    pub timestamp_ms: u64,
    pub text: String,
    pub translation: Option<String>,
}

/// Parsed, chronologically sorted synchronized lyrics.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParsedLyrics {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub offset_ms: i64,
    pub lines: Vec<LyricLine>,
}

impl ParsedLyrics {
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// Binary-searches the active lyric index at `position_ms`.
    pub fn line_index_at(&self, position_ms: u64) -> Option<usize> {
        let after = self
            .lines
            .partition_point(|line| line.timestamp_ms <= position_ms);
        after.checked_sub(1)
    }

    /// Binary-searches the active [`LyricLine`] at `position_ms`.
    pub fn line_at(&self, position_ms: u64) -> Option<&LyricLine> {
        self.line_index_at(position_ms)
            .and_then(|idx| self.lines.get(idx))
    }

    /// Returns the active non-empty lyric text at `position_ms` (skipping instrumental breaks).
    pub fn current_text_at(&self, position_ms: u64) -> Option<&str> {
        let line = self.line_at(position_ms)?;
        let text = line.text.trim();
        (!text.is_empty()).then_some(text)
    }

    /// Slices up to 5 synchronized lyric lines centered on `elapsed_ms + offset_ms`
    /// (typically 2 previous + current + 2 next, expanding smoothly at intro/outro).
    ///
    /// Returns `has_lyrics: false` when no non-empty lyric lines exist (never fabricates lyrics
    /// from the song title).
    pub fn display_window_at(&self, elapsed_ms: i64, offset_ms: i32) -> LyricDisplayWindow {
        const CONTEXT_RADIUS: usize = 2;
        const MAX_NEIGHBORS: usize = CONTEXT_RADIUS * 2;

        let upcoming_from_start: Vec<String> = self
            .lines
            .iter()
            .filter_map(|l| {
                let trimmed = l.text.trim();
                (!trimmed.is_empty()).then(|| trimmed.to_owned())
            })
            .take(MAX_NEIGHBORS)
            .collect();
        let Some(first_non_empty) = upcoming_from_start.first() else {
            return LyricDisplayWindow::default();
        };

        let effective_ms = elapsed_ms.saturating_add(i64::from(offset_ms)).max(0) as u64;
        let Some(idx) = self.line_index_at(effective_ms) else {
            return LyricDisplayWindow {
                prev_line: String::new(),
                current_line: String::new(),
                next_line: first_non_empty.clone(),
                prev_lines: Vec::new(),
                next_lines: upcoming_from_start,
                has_lyrics: true,
                loading: false,
                error: None,
            };
        };

        let current_line = self
            .lines
            .get(idx)
            .map(|l| l.text.trim().to_owned())
            .unwrap_or_default();
        let all_prev: Vec<String> = self.lines[..idx]
            .iter()
            .rev()
            .filter_map(|l| {
                let trimmed = l.text.trim();
                (!trimmed.is_empty()).then(|| trimmed.to_owned())
            })
            .take(MAX_NEIGHBORS)
            .collect();
        let all_next: Vec<String> = self.lines[idx + 1..]
            .iter()
            .filter_map(|l| {
                let trimmed = l.text.trim();
                (!trimmed.is_empty()).then(|| trimmed.to_owned())
            })
            .take(MAX_NEIGHBORS)
            .collect();

        let prev_take = all_prev
            .len()
            .min(CONTEXT_RADIUS + CONTEXT_RADIUS.saturating_sub(all_next.len()));
        let next_take = all_next
            .len()
            .min(CONTEXT_RADIUS + CONTEXT_RADIUS.saturating_sub(all_prev.len()));

        let mut prev_lines: Vec<String> = all_prev.into_iter().take(prev_take).collect();
        prev_lines.reverse();
        let next_lines: Vec<String> = all_next.into_iter().take(next_take).collect();
        let prev_line = prev_lines.last().cloned().unwrap_or_default();
        let next_line = next_lines.first().cloned().unwrap_or_default();

        LyricDisplayWindow {
            prev_line,
            current_line,
            next_line,
            prev_lines,
            next_lines,
            has_lyrics: true,
            loading: false,
            error: None,
        }
    }

    /// Attaches translated lyric lines whose timestamps align within `±50 ms`.
    pub fn merge_translation(&mut self, translated: &ParsedLyrics) {
        if translated.lines.is_empty() {
            return;
        }
        for line in &mut self.lines {
            if line.text.is_empty() {
                continue;
            }
            let pos = translated
                .lines
                .partition_point(|t| t.timestamp_ms < line.timestamp_ms);
            let candidates = [pos.checked_sub(1), Some(pos)];
            let best = candidates
                .into_iter()
                .flatten()
                .filter_map(|idx| translated.lines.get(idx))
                .filter(|t| !t.text.is_empty())
                .min_by_key(|t| t.timestamp_ms.abs_diff(line.timestamp_ms));
            if let Some(matched) = best
                && matched.timestamp_ms.abs_diff(line.timestamp_ms) <= 50
            {
                line.translation = Some(matched.text.clone());
            }
        }
    }
}

/// Query describing the currently playing track.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackQuery {
    pub title: String,
    pub artist: String,
    pub duration_ms: Option<u64>,
    pub source_hint: MusicSourceHint,
}

impl TrackQuery {
    pub fn new(title: impl Into<String>, artist: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            artist: artist.into(),
            duration_ms: None,
            source_hint: MusicSourceHint::Generic,
        }
    }

    pub fn cache_key(&self) -> String {
        let norm_artist = normalize_track_text(&self.artist);
        let norm_title = normalize_track_text(&self.title);
        format!("{norm_artist}|{norm_title}")
    }
}

/// Online lyric search candidate prior to final ranking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LyricCandidate {
    pub title: String,
    pub artist: String,
    pub duration_ms: Option<u64>,
    pub lrc_raw: String,
    pub translation_lrc: Option<String>,
    pub source: &'static str,
}

/// Variant markers preserved separately during track-name denoising for candidate scoring.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TrackVariantFlags {
    pub is_live: bool,
    pub is_remix: bool,
    pub is_acoustic: bool,
    pub is_instrumental: bool,
    pub is_dj: bool,
}

/// Parses standard LRC text (`[mm:ss]`, `[mm:ss.xx]`, `[mm:ss.xxx]`, multi-timestamp lines,
/// `[ti:]`, `[ar:]`, and `[offset:]`) into chronologically sorted [`ParsedLyrics`].
pub fn parse_lrc(raw: &str) -> ParsedLyrics {
    let mut title = None;
    let mut artist = None;
    let mut offset_ms: i64 = 0;
    let mut raw_entries: Vec<(u64, String)> = Vec::new();

    for raw_line in raw.trim_start_matches('\u{feff}').lines() {
        let mut rest = raw_line.trim();
        if rest.is_empty() {
            continue;
        }
        let mut timestamps = Vec::new();
        while let Some((tag, after)) = rest
            .strip_prefix('[')
            .and_then(|inner| inner.split_once(']'))
        {
            rest = after;
            if let Some(ms) = parse_lrc_timestamp(tag) {
                if timestamps.len() < MAX_TIMESTAMPS_PER_LINE {
                    timestamps.push(ms);
                }
            } else if let Some((meta_k, meta_v)) = tag.split_once(':') {
                let val = meta_v.trim();
                match meta_k.trim().to_ascii_lowercase().as_str() {
                    "ti" if !val.is_empty() => title = Some(val.to_owned()),
                    "ar" if !val.is_empty() => artist = Some(val.to_owned()),
                    "offset" => {
                        if let Ok(parsed) = val.parse::<i64>() {
                            offset_ms = parsed;
                        }
                    }
                    _ => {}
                }
            }
        }
        if timestamps.is_empty() {
            continue;
        }
        let text: String = rest.trim().chars().take(256).collect();
        for ts in timestamps {
            raw_entries.push((ts, text.clone()));
        }
    }

    let mut lines: Vec<LyricLine> = raw_entries
        .into_iter()
        .map(|(ts, text)| LyricLine {
            timestamp_ms: apply_offset_ms(ts, offset_ms),
            text,
            translation: None,
        })
        .collect();
    lines.sort_by_key(|line| line.timestamp_ms);

    ParsedLyrics {
        title,
        artist,
        offset_ms,
        lines,
    }
}

fn parse_lrc_timestamp(tag: &str) -> Option<u64> {
    let trimmed = tag.trim();
    let (min_str, sec_part) = trimmed.split_once(':')?;
    if min_str.is_empty() || !min_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let minutes: u64 = min_str.parse().ok()?;
    let (sec_str, frac_str) = match sec_part.split_once('.') {
        Some((s, f)) => (s, Some(f)),
        None => match sec_part.split_once(':') {
            Some((s, f)) => (s, Some(f)),
            None => (sec_part, None),
        },
    };
    if sec_str.is_empty() || !sec_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let seconds: u64 = sec_str.parse().ok()?;
    if seconds >= 60 {
        return None;
    }
    let millis = match frac_str {
        None => 0u64,
        Some(frac) => {
            if frac.is_empty() || !frac.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let prefix: String = frac.chars().take(3).collect();
            let raw_val: u64 = prefix.parse().ok()?;
            match prefix.len() {
                1 => raw_val.checked_mul(100)?,
                2 => raw_val.checked_mul(10)?,
                _ => raw_val,
            }
        }
    };
    let min_ms = minutes.checked_mul(60_000)?;
    let sec_ms = seconds.checked_mul(1_000)?;
    min_ms.checked_add(sec_ms)?.checked_add(millis)
}

fn apply_offset_ms(timestamp_ms: u64, offset_ms: i64) -> u64 {
    if offset_ms >= 0 {
        timestamp_ms.saturating_add(offset_ms as u64)
    } else {
        timestamp_ms.saturating_sub(offset_ms.unsigned_abs())
    }
}

/// Extracts Live / Remix / Acoustic / DJ / Instrumental variant markers from a track string.
pub fn extract_variant_flags(raw: &str) -> TrackVariantFlags {
    let low = raw.to_ascii_lowercase();
    TrackVariantFlags {
        is_live: contains_word_or_cjk(&low, "live") || raw.contains("现场"),
        is_remix: contains_word_or_cjk(&low, "remix")
            || contains_word_or_cjk(&low, "mix")
            || raw.contains("混音"),
        is_acoustic: contains_word_or_cjk(&low, "acoustic")
            || contains_word_or_cjk(&low, "unplugged")
            || raw.contains("木吉他"),
        is_instrumental: contains_word_or_cjk(&low, "instrumental")
            || contains_word_or_cjk(&low, "karaoke")
            || raw.contains("伴奏")
            || raw.contains("纯音乐"),
        is_dj: contains_word_or_cjk(&low, "dj"),
    }
}

/// Normalizes a song title or artist string for matching by stripping video/audio quality tags,
/// `feat.` / `ft.` credits, punctuation noise, and extra whitespace.
pub fn normalize_track_text(raw: &str) -> String {
    let mut work = raw
        .replace(['（', '【', '［', '['], "(")
        .replace(['）', '】', '］', ']'], ")");
    work = strip_parenthesized_noise(&work);

    let lower = work.to_ascii_lowercase();
    for marker in [" feat.", " feat ", " ft.", " ft ", " featuring "] {
        if let Some(idx) = lower.find(marker) {
            work.truncate(idx);
            break;
        }
    }

    let mut cleaned = String::with_capacity(work.len());
    let mut prev_space = true;
    for ch in work.chars() {
        let lower_ch = ch.to_ascii_lowercase();
        let keep = lower_ch.is_alphanumeric() || is_cjk_char(lower_ch);
        if keep {
            cleaned.push(lower_ch);
            prev_space = false;
        } else if !prev_space {
            cleaned.push(' ');
            prev_space = true;
        }
    }
    cleaned.trim().to_owned()
}

/// Scores how well an online [`LyricCandidate`] matches a [`TrackQuery`].
///
/// Higher score is better; studio-vs-Live/Remix mismatches receive an explicit penalty so
/// studio recordings prefer studio LRC and live tracks prefer live LRC.
pub fn score_candidate(query: &TrackQuery, candidate: &LyricCandidate) -> i32 {
    let q_title = normalize_track_text(&query.title);
    let c_title = normalize_track_text(&candidate.title);
    let q_artist = normalize_track_text(&query.artist);
    let c_artist = normalize_track_text(&candidate.artist);

    let mut score = 0i32;
    if !q_title.is_empty() && !c_title.is_empty() {
        if q_title == c_title {
            score += 100;
        } else if c_title.contains(&q_title) || q_title.contains(&c_title) {
            score += 55;
        } else {
            score += token_overlap_score(&q_title, &c_title, 40);
        }
    }

    if !q_artist.is_empty() && !c_artist.is_empty() {
        if q_artist == c_artist {
            score += 60;
        } else if c_artist.contains(&q_artist) || q_artist.contains(&c_artist) {
            score += 35;
        } else {
            score += token_overlap_score(&q_artist, &c_artist, 25);
        }
    }

    let q_flags = extract_variant_flags(&query.title);
    let c_flags = extract_variant_flags(&candidate.title);
    score += variant_alignment_score(q_flags.is_live, c_flags.is_live, 25, -35);
    score += variant_alignment_score(q_flags.is_remix, c_flags.is_remix, 25, -35);
    score += variant_alignment_score(q_flags.is_acoustic, c_flags.is_acoustic, 15, -20);
    score += variant_alignment_score(q_flags.is_dj, c_flags.is_dj, 15, -30);
    score += variant_alignment_score(q_flags.is_instrumental, c_flags.is_instrumental, 20, -40);

    if let (Some(qd), Some(cd)) = (query.duration_ms, candidate.duration_ms) {
        let diff = qd.abs_diff(cd);
        if diff <= 2_000 {
            score += 20;
        } else if diff <= 5_000 {
            score += 10;
        } else if diff > 15_000 {
            score -= 20;
        }
    }

    if candidate.source == query.source_hint.provider_tag() {
        score += 10;
    }
    score
}

const fn variant_alignment_score(query_has: bool, cand_has: bool, match_bonus: i32, penalty: i32) -> i32 {
    match (query_has, cand_has) {
        (true, true) => match_bonus,
        (false, false) => 0,
        _ => penalty,
    }
}

/// Bounded in-memory LRU cache backed by an optional on-disk `.lrc` directory.
#[derive(Debug)]
pub struct LyricsCache {
    capacity: usize,
    order: VecDeque<String>,
    entries: HashMap<String, Arc<ParsedLyrics>>,
    disk_dir: Option<PathBuf>,
}

impl LyricsCache {
    pub fn new(capacity: usize, disk_dir: Option<PathBuf>) -> Self {
        Self {
            capacity: capacity.max(1),
            order: VecDeque::new(),
            entries: HashMap::new(),
            disk_dir,
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Looks up cached lyrics by key as an `Arc<ParsedLyrics>` (zero deep cloning on hot path),
    /// promoting hits in the LRU and falling back to disk cache.
    pub fn lookup_arc(&mut self, key: &str) -> Option<Arc<ParsedLyrics>> {
        if let Some(hit) = self.entries.get(key).cloned() {
            self.promote_key(key);
            return Some(hit);
        }
        let disk_path = self.disk_path_for(key)?;
        let raw = fs::read_to_string(disk_path).ok()?;
        let parsed = parse_lrc(&raw);
        if parsed.is_empty() {
            return None;
        }
        let shared = Arc::new(parsed);
        self.insert_memory_only(key.to_owned(), Arc::clone(&shared));
        Some(shared)
    }

    /// Looks up cached lyrics by key, promoting hits in the LRU and falling back to disk cache.
    pub fn lookup(&mut self, key: &str) -> Option<ParsedLyrics> {
        self.lookup_arc(key).map(|arc| (*arc).clone())
    }

    /// Inserts lyrics into memory LRU (evicting oldest entry if full) and persists raw LRC to disk.
    pub fn insert(&mut self, key: String, raw_lrc: Option<&str>, parsed: ParsedLyrics) {
        if let (Some(raw), Some(path)) = (raw_lrc, self.disk_path_for(&key)) {
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::write(path, raw);
        }
        self.insert_memory_only(key, Arc::new(parsed));
    }

    fn insert_memory_only(&mut self, key: String, parsed: Arc<ParsedLyrics>) {
        if self.entries.contains_key(&key) {
            self.entries.insert(key.clone(), parsed);
            self.promote_key(&key);
            return;
        }
        if self.entries.len() >= self.capacity
            && let Some(evicted) = self.order.pop_front()
        {
            self.entries.remove(&evicted);
        }
        self.order.push_back(key.clone());
        self.entries.insert(key, parsed);
    }

    fn promote_key(&mut self, key: &str) {
        if let Some(pos) = self.order.iter().position(|k| k == key) {
            self.order.remove(pos);
        }
        self.order.push_back(key.to_owned());
    }

    fn disk_path_for(&self, key: &str) -> Option<PathBuf> {
        let dir = self.disk_dir.as_ref()?;
        Some(dir.join(format!("{:016x}.lrc", fnv1a64(key.as_bytes()))))
    }
}

#[derive(Debug, Clone)]
struct NegativeCacheEntry {
    failed_at: Instant,
    error: Option<String>,
}

pub(crate) struct InFlightGuard {
    in_flight: Arc<Mutex<HashSet<String>>>,
    key: String,
}

impl InFlightGuard {
    pub(crate) fn acquire(in_flight: &Arc<Mutex<HashSet<String>>>, key: String) -> Option<Self> {
        if !in_flight.lock().unwrap_or_else(|e| e.into_inner()).insert(key.clone()) {
            return None;
        }
        Some(Self { in_flight: Arc::clone(in_flight), key })
    }
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        self.in_flight.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.key);
    }
}

type LyricsOnChange = Arc<dyn Fn() + Send + Sync>;

/// Thread-safe, non-blocking online lyrics engine with LRU + disk cache and negative cache.
#[derive(Clone)]
pub struct OnlineLyricsEngine {
    cache: Arc<Mutex<LyricsCache>>,
    in_flight: Arc<Mutex<HashSet<String>>>,
    negative_cache: Arc<Mutex<HashMap<String, NegativeCacheEntry>>>,
    on_change: Arc<RwLock<Option<LyricsOnChange>>>,
}

impl std::fmt::Debug for OnlineLyricsEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OnlineLyricsEngine")
            .field("cache", &self.cache)
            .field("in_flight", &self.in_flight)
            .finish()
    }
}

impl Default for OnlineLyricsEngine {
    fn default() -> Self {
        Self::new(DEFAULT_LRU_CAPACITY, None)
    }
}

impl OnlineLyricsEngine {
    pub fn new(lru_capacity: usize, cache_dir: Option<PathBuf>) -> Self {
        Self {
            cache: Arc::new(Mutex::new(LyricsCache::new(lru_capacity, cache_dir))),
            in_flight: Arc::new(Mutex::new(HashSet::new())),
            negative_cache: Arc::new(Mutex::new(HashMap::new())),
            on_change: Arc::new(RwLock::new(None)),
        }
    }

    /// Registers a completion callback invoked whenever a background lyrics fetch finishes.
    pub fn set_on_change<F>(&self, cb: F)
    where
        F: Fn() + Send + Sync + 'static,
    {
        let mut slot = self.on_change.write().unwrap_or_else(|e| e.into_inner());
        *slot = Some(Arc::new(cb));
    }

    /// Synchronously checks memory LRU & disk cache without issuing any network requests.
    pub fn lookup_cached(&self, query: &TrackQuery) -> Option<ParsedLyrics> {
        self.lookup_cached_arc(query).map(|arc| (*arc).clone())
    }

    fn lookup_cached_arc(&self, query: &TrackQuery) -> Option<Arc<ParsedLyrics>> {
        let key = query.cache_key();
        if key == "|" {
            return None;
        }
        self.cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .lookup_arc(&key)
    }

    /// Inserts pre-parsed lyrics directly into the engine cache (useful for local fallback/tests).
    pub fn put_cached(&self, query: &TrackQuery, raw_lrc: Option<&str>, parsed: ParsedLyrics) {
        let key = query.cache_key();
        if key != "|" {
            self.negative_cache
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&key);
            self.cache
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(key, raw_lrc, parsed);
        }
    }

    /// Removes any negative-cache entry for `query` so a fresh online lookup can be attempted.
    pub fn clear_negative_cache(&self, query: &TrackQuery) -> bool {
        let key = query.cache_key();
        if key == "|" {
            return false;
        }
        self.negative_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&key)
            .is_some()
    }

    #[cfg(test)]
    pub(crate) fn record_negative_cache(&self, query: &TrackQuery, error: Option<String>) {
        let key = query.cache_key();
        if key != "|" {
            insert_negative_entry(&self.negative_cache, key, error);
        }
    }

    fn lookup_negative_cache(&self, key: &str) -> Option<Option<String>> {
        let mut map = self.negative_cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = map.get(key) {
            if entry.failed_at.elapsed() < NEGATIVE_CACHE_TTL {
                return Some(entry.error.clone());
            }
            map.remove(key);
        }
        None
    }

    /// Queries the multi-line [`LyricDisplayWindow`] at `elapsed_ms + offset_ms`.
    ///
    /// - Hits memory/disk cache first (even when `allow_online` is `false`).
    /// - On miss with `allow_online == true`, triggers an asynchronous fetch (unless already
    ///   negative-cached) and returns `loading: true`.
    /// - When confirmed absent or disabled, returns `has_lyrics: false` without substituting the
    ///   song title.
    pub fn query_lyric_window(
        &self,
        artist: &str,
        title: &str,
        duration_secs: u32,
        elapsed_ms: i64,
        offset_ms: i32,
        allow_online: bool,
    ) -> LyricDisplayWindow {
        let query = build_track_query(artist, title, duration_secs);
        if query.title.is_empty() || query.cache_key() == "|" {
            return LyricDisplayWindow::default();
        }
        if let Some(parsed) = self.lookup_cached_arc(&query) {
            return parsed.display_window_at(elapsed_ms, offset_ms);
        }
        if !allow_online {
            return LyricDisplayWindow::default();
        }
        let key = query.cache_key();
        if self
            .in_flight
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&key)
        {
            return LyricDisplayWindow {
                loading: true,
                ..Default::default()
            };
        }
        if let Some(err) = self.lookup_negative_cache(&key) {
            return LyricDisplayWindow {
                has_lyrics: false,
                loading: false,
                error: err,
                ..Default::default()
            };
        }
        let _ = self.request_lyrics_async(query);
        LyricDisplayWindow {
            loading: true,
            ..Default::default()
        }
    }

    /// Clears the negative cache for `(artist, title, duration_secs)` and triggers a fresh
    /// asynchronous lookup when `allow_online` is `true`.
    pub fn retry_online_lyrics(
        &self,
        artist: &str,
        title: &str,
        duration_secs: u32,
        allow_online: bool,
    ) {
        let query = build_track_query(artist, title, duration_secs);
        if query.title.is_empty() {
            return;
        }
        let _ = self.clear_negative_cache(&query);
        if allow_online {
            let _ = self.request_lyrics_async(query);
        }
    }

    /// Non-blocking lyrics request: returns cached lyrics immediately if available, or spawns a
    /// deduplicated background fetch thread that silently populates the cache on success.
    pub fn request_lyrics_async(&self, query: TrackQuery) -> Option<ParsedLyrics> {
        if let Some(hit) = self.lookup_cached(&query) {
            return Some(hit);
        }
        let key = query.cache_key();
        if key == "|" || self.lookup_negative_cache(&key).is_some() {
            return None;
        }
        let guard = InFlightGuard::acquire(&self.in_flight, key.clone())?;
        let cache = Arc::clone(&self.cache);
        let in_flight = Arc::clone(&self.in_flight);
        let negative_cache = Arc::clone(&self.negative_cache);
        let on_change = Arc::clone(&self.on_change);
        let spawned = std::thread::Builder::new()
            .name("sense-lyrics".to_owned())
            .spawn(move || {
                let guard = guard;
                match fetch_best_online_lyrics(&query) {
                    Some((raw, parsed)) if !parsed.is_empty() => {
                        negative_cache
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .remove(&guard.key);
                        cache
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .insert(guard.key.clone(), Some(&raw), parsed);
                    }
                    _ => {
                        insert_negative_entry(
                            &negative_cache,
                            guard.key.clone(),
                            Some("未找到在线歌词".to_owned()),
                        );
                    }
                }
                drop(guard);
                let cb = on_change.read().unwrap_or_else(|e| e.into_inner()).clone();
                if let Some(cb) = cb {
                    cb();
                }
            });
        if spawned.is_err() {
            in_flight.lock().unwrap_or_else(|e| e.into_inner()).remove(&key);
        }
        None
    }

    /// Blocking online lookup (for background workers); silently returns `None` on any error.
    pub fn fetch_lyrics_blocking(&self, query: &TrackQuery) -> Option<ParsedLyrics> {
        if let Some(hit) = self.lookup_cached(query) {
            return Some(hit);
        }
        let key = query.cache_key();
        let (raw, parsed) = fetch_best_online_lyrics(query)?;
        self.negative_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&key);
        self.cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, Some(&raw), parsed.clone());
        Some(parsed)
    }
}

fn build_track_query(artist: &str, title: &str, duration_secs: u32) -> TrackQuery {
    TrackQuery {
        title: title.trim().to_owned(),
        artist: artist.trim().to_owned(),
        duration_ms: (duration_secs > 0).then(|| u64::from(duration_secs) * 1_000),
        source_hint: MusicSourceHint::Generic,
    }
}

fn insert_negative_entry(
    slot: &Arc<Mutex<HashMap<String, NegativeCacheEntry>>>,
    key: String,
    error: Option<String>,
) {
    let mut map = slot.lock().unwrap_or_else(|e| e.into_inner());
    if map.len() >= MAX_NEGATIVE_CACHE_ENTRIES {
        map.retain(|_, v| v.failed_at.elapsed() < NEGATIVE_CACHE_TTL);
        if map.len() >= MAX_NEGATIVE_CACHE_ENTRIES
            && let Some(oldest_key) = map
                .iter()
                .min_by_key(|(_, v)| v.failed_at)
                .map(|(k, _)| k.clone())
        {
            map.remove(&oldest_key);
        }
    }
    map.insert(
        key,
        NegativeCacheEntry {
            failed_at: Instant::now(),
            error,
        },
    );
}

fn strip_parenthesized_noise(input: &str) -> String {
    const NOISE_KEYWORDS: &[&str] = &[
        "official", "video", "audio", "mv", "hd", "hq", "sq", "hi-res", "explicit",
        "lyrics", "lyric", "remastered", "无损", "完整版", "原声带", "主题曲", "片尾曲", "插曲",
    ];
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(open) = rest.find('(') {
        out.push_str(&rest[..open]);
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find(')') else {
            out.push_str(&rest[open..]);
            return out;
        };
        let inside = &after_open[..close];
        let inside_low = inside.to_ascii_lowercase();
        let is_noise = NOISE_KEYWORDS.iter().any(|kw| inside_low.contains(kw))
            || inside_low.starts_with("feat")
            || inside_low.starts_with("ft.");
        if !is_noise {
            out.push(' ');
            out.push_str(inside);
            out.push(' ');
        }
        rest = &after_open[close + 1..];
    }
    out.push_str(rest);
    out
}

fn contains_word_or_cjk(haystack_lower: &str, needle: &str) -> bool {
    haystack_lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|tok| tok == needle)
}

fn is_cjk_char(c: char) -> bool {
    matches!(
        c as u32,
        0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF
    )
}

fn token_overlap_score(a: &str, b: &str, max_score: i32) -> i32 {
    let set_a: HashSet<&str> = a.split_whitespace().collect();
    let set_b: HashSet<&str> = b.split_whitespace().collect();
    if set_a.is_empty() || set_b.is_empty() {
        return 0;
    }
    let inter = set_a.intersection(&set_b).count();
    let union = set_a.union(&set_b).count().max(1);
    ((inter as f32 / union as f32) * max_score as f32).round() as i32
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// Checks if a local `.lrc` file exists in `dir` for `(artist, title)` so callers can prioritize
/// NanoDock's local lyrics before querying [`OnlineLyricsEngine`].
pub fn has_local_lrc_file(dir: &Path, artist: &str, title: &str) -> bool {
    for stem in [format!("{artist} - {title}"), title.to_owned()] {
        if stem.len() > 240
            || stem.contains(['/', '\\', ':', '\0', '<', '>', '"', '|', '?', '*'])
        {
            continue;
        }
        if dir.join(format!("{stem}.lrc")).is_file() {
            return true;
        }
    }
    false
}
