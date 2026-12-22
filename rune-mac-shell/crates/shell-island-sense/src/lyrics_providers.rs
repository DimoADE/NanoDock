//! Pure-Rust HTTP online lyrics providers (NetEase Cloud Music, QQ Music, Kugou, and LRCLIB).
//!
//! All network, TLS, timeout, and JSON decoding errors silently degrade to empty results so
//! online lyrics lookup never blocks or panics the caller.

use std::io::Read;
use std::sync::OnceLock;
use std::time::Duration;

use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use ureq::config::Config;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::online_lyrics::{
    LyricCandidate, MusicSourceHint, ParsedLyrics, TrackQuery, normalize_track_text, parse_lrc,
    score_candidate,
};

const HTTP_TIMEOUT_SECS: u64 = 4;
const MAX_HTTP_BYTES: usize = 512 * 1024;
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) NanoDock/0.2";

fn shared_http_agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        Config::builder()
            .tls_config(tls)
            .timeout_global(Some(Duration::from_secs(HTTP_TIMEOUT_SECS)))
            .max_redirects(3)
            .build()
            .into()
    })
}

fn http_get_text(url: &str, referer: Option<&str>) -> Option<String> {
    let mut req = shared_http_agent()
        .get(url)
        .header("User-Agent", USER_AGENT)
        .header("Accept", "application/json, text/plain, */*");
    if let Some(r) = referer {
        req = req.header("Referer", r);
    }
    let resp = req.call().ok()?;
    let mut reader = resp
        .into_body()
        .into_reader()
        .take((MAX_HTTP_BYTES + 1) as u64);
    let mut buf = Vec::new();
    reader.read_to_end(&mut buf).ok()?;
    if buf.len() > MAX_HTTP_BYTES {
        return None;
    }
    String::from_utf8(buf).ok()
}

pub(crate) fn fetch_best_online_lyrics(query: &TrackQuery) -> Option<(String, ParsedLyrics)> {
    let providers: [&str; 4] = match query.source_hint {
        MusicSourceHint::NetEase => ["netease", "lrclib", "kugou", "qqmusic"],
        MusicSourceHint::QqMusic => ["qqmusic", "netease", "lrclib", "kugou"],
        MusicSourceHint::Kugou => ["kugou", "netease", "lrclib", "qqmusic"],
        MusicSourceHint::SodaMusic | MusicSourceHint::Generic => {
            ["netease", "lrclib", "kugou", "qqmusic"]
        }
    };

    let mut all_candidates = Vec::new();
    for provider in providers {
        let mut found = match provider {
            "netease" => search_netease(query),
            "qqmusic" => search_qqmusic(query),
            "kugou" => search_kugou(query),
            _ => search_lrclib(query),
        };
        all_candidates.append(&mut found);
        if all_candidates
            .iter()
            .any(|c| score_candidate(query, c) >= 130)
        {
            break;
        }
    }

    let best = all_candidates
        .into_iter()
        .max_by_key(|c| score_candidate(query, c))?;
    if score_candidate(query, &best) < 30 {
        return None;
    }
    let mut parsed = parse_lrc(&best.lrc_raw);
    if parsed.is_empty() {
        return None;
    }
    if let Some(t_raw) = &best.translation_lrc {
        let translated = parse_lrc(t_raw);
        parsed.merge_translation(&translated);
    }
    Some((best.lrc_raw, parsed))
}

fn encode_query(text: &str) -> String {
    utf8_percent_encode(text.trim(), NON_ALPHANUMERIC).to_string()
}

fn build_search_keyword(query: &TrackQuery) -> String {
    let title = normalize_track_text(&query.title);
    let artist = normalize_track_text(&query.artist);
    if artist.is_empty() {
        title
    } else {
        format!("{title} {artist}")
    }
}

fn search_netease(query: &TrackQuery) -> Vec<LyricCandidate> {
    let kw = encode_query(&build_search_keyword(query));
    if kw.is_empty() {
        return Vec::new();
    }
    let url = format!("https://music.163.com/api/search/get?s={kw}&type=1&limit=3");
    let Some(body) = http_get_text(&url, Some("https://music.163.com/")) else {
        return Vec::new();
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&body) else {
        return Vec::new();
    };
    let Some(songs) = json["result"]["songs"].as_array() else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for song in songs.iter().take(2) {
        let Some(id) = song["id"].as_u64() else {
            continue;
        };
        let title = song["name"].as_str().unwrap_or_default().to_owned();
        let artist = song["artists"]
            .as_array()
            .and_then(|arr| arr.first())
            .and_then(|a| a["name"].as_str())
            .unwrap_or_default()
            .to_owned();
        let duration_ms = song["duration"].as_u64();
        let lrc_url = format!("https://music.163.com/api/song/lyric?id={id}&lv=1&tv=1");
        let Some(lrc_body) = http_get_text(&lrc_url, Some("https://music.163.com/")) else {
            continue;
        };
        let Ok(lrc_json) = serde_json::from_str::<serde_json::Value>(&lrc_body) else {
            continue;
        };
        let Some(lrc_raw) = lrc_json["lrc"]["lyric"].as_str() else {
            continue;
        };
        if lrc_raw.trim().is_empty() {
            continue;
        }
        let translation_lrc = lrc_json["tlyric"]["lyric"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .map(ToOwned::to_owned);
        out.push(LyricCandidate {
            title,
            artist,
            duration_ms,
            lrc_raw: lrc_raw.to_owned(),
            translation_lrc,
            source: "netease",
        });
    }
    out
}

fn search_qqmusic(query: &TrackQuery) -> Vec<LyricCandidate> {
    let kw = encode_query(&build_search_keyword(query));
    if kw.is_empty() {
        return Vec::new();
    }
    let url = format!("https://c.y.qq.com/soso/fcgi-bin/client_search_cp?w={kw}&format=json&n=2");
    let Some(body) = http_get_text(&url, Some("https://y.qq.com/")) else {
        return Vec::new();
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&body) else {
        return Vec::new();
    };
    let Some(list) = json["data"]["song"]["list"].as_array() else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for song in list.iter().take(2) {
        let Some(songmid) = song["songmid"].as_str() else {
            continue;
        };
        let title = song["songname"].as_str().unwrap_or_default().to_owned();
        let artist = song["singer"]
            .as_array()
            .and_then(|arr| arr.first())
            .and_then(|s| s["name"].as_str())
            .unwrap_or_default()
            .to_owned();
        let duration_ms = song["interval"].as_u64().map(|s| s.saturating_mul(1_000));
        let lrc_url = format!(
            "https://c.y.qq.com/lyric/fcgi-bin/fcg_query_lyric_new.fcg?songmid={}&format=json&nobase64=1",
            encode_query(songmid)
        );
        let Some(lrc_body) = http_get_text(&lrc_url, Some("https://y.qq.com/")) else {
            continue;
        };
        let Ok(lrc_json) = serde_json::from_str::<serde_json::Value>(&lrc_body) else {
            continue;
        };
        let Some(raw) = lrc_json["lyric"].as_str() else {
            continue;
        };
        if !raw.contains('[') {
            continue;
        }
        out.push(LyricCandidate {
            title,
            artist,
            duration_ms,
            lrc_raw: raw.to_owned(),
            translation_lrc: None,
            source: "qqmusic",
        });
    }
    out
}

fn search_kugou(query: &TrackQuery) -> Vec<LyricCandidate> {
    let kw = encode_query(&build_search_keyword(query));
    if kw.is_empty() {
        return Vec::new();
    }
    let duration = query.duration_ms.unwrap_or(0);
    let url = format!(
        "https://krcs.kugou.com/search?ver=1&man=yes&client=mobi&keyword={kw}&duration={duration}"
    );
    let Some(body) = http_get_text(&url, None) else {
        return Vec::new();
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&body) else {
        return Vec::new();
    };
    let Some(candidates) = json["candidates"].as_array() else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for item in candidates.iter().take(2) {
        let (Some(id), Some(accesskey)) = (item["id"].as_str(), item["accesskey"].as_str()) else {
            continue;
        };
        let dl_url = format!(
            "https://lyrics.kugou.com/download?ver=1&client=pc&id={}&accesskey={}&fmt=lrc&charset=utf8",
            encode_query(id),
            encode_query(accesskey)
        );
        let Some(dl_body) = http_get_text(&dl_url, None) else {
            continue;
        };
        let Ok(dl_json) = serde_json::from_str::<serde_json::Value>(&dl_body) else {
            continue;
        };
        let Some(b64) = dl_json["content"].as_str() else {
            continue;
        };
        let Some(decoded) = decode_base64_utf8(b64) else {
            continue;
        };
        if !decoded.contains('[') {
            continue;
        }
        out.push(LyricCandidate {
            title: item["song"].as_str().unwrap_or(&query.title).to_owned(),
            artist: item["singer"].as_str().unwrap_or(&query.artist).to_owned(),
            duration_ms: item["duration"].as_u64(),
            lrc_raw: decoded,
            translation_lrc: None,
            source: "kugou",
        });
    }
    out
}

fn search_lrclib(query: &TrackQuery) -> Vec<LyricCandidate> {
    let kw = encode_query(&build_search_keyword(query));
    if kw.is_empty() {
        return Vec::new();
    }
    let url = format!("https://lrclib.net/api/search?q={kw}");
    let Some(body) = http_get_text(&url, None) else {
        return Vec::new();
    };
    let Ok(items) = serde_json::from_str::<Vec<serde_json::Value>>(&body) else {
        return Vec::new();
    };

    items
        .into_iter()
        .take(3)
        .filter_map(|item| {
            let lrc = item["syncedLyrics"].as_str()?.trim();
            if lrc.is_empty() {
                return None;
            }
            Some(LyricCandidate {
                title: item["trackName"].as_str().unwrap_or_default().to_owned(),
                artist: item["artistName"].as_str().unwrap_or_default().to_owned(),
                duration_ms: item["duration"]
                    .as_f64()
                    .map(|secs| (secs.max(0.0) * 1000.0).round() as u64),
                lrc_raw: lrc.to_owned(),
                translation_lrc: None,
                source: "lrclib",
            })
        })
        .collect()
}

fn decode_base64_utf8(input: &str) -> Option<String> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u8;
    for b in input.bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\r' | b'\n' | b' ' | b'\t' => continue,
            _ => return None,
        };
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    String::from_utf8(out).ok()
}
