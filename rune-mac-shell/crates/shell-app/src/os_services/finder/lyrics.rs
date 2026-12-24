//! Optional local UTF-8 lyrics: <settings directory>/lyrics/<artist> - <title>.lrc,
//! falling back to <title>.lrc and then the current song title.
use std::io::Read;
use std::path::Path;

use super::ShellRuntime;

#[derive(Default)]
pub(super) struct Lyrics {
    track: (String, String),
    lines: Vec<(u64, String)>,
}

impl Lyrics {
    pub(super) fn current(&mut self, runtime: &ShellRuntime) -> Option<String> {
        let track = {
            let media = runtime.telemetry.last_media_playback.read().ok()?;
            if !media.active || !media.is_playing || media.title.trim().is_empty() {
                return None;
            }
            (media.artist.clone(), media.title.clone())
        };
        if self.track != track {
            let dir = runtime
                .stores.settings_store
                .lock()
                .ok()?
                .path()
                .parent()?
                .join("lyrics");
            self.track = track;
            self.lines = load(&dir, &self.track.0, &self.track.1);
        }
        if !self.lines.is_empty()
            && let Some(ms) = runtime
                .os_services_hub()
                .and_then(|hub| hub.playback_millis())
        {
            let after = self.lines.partition_point(|(at, _)| *at <= ms);
            if after > 0 && !self.lines[after - 1].1.is_empty() {
                return Some(self.lines[after - 1].1.clone());
            }
        }
        Some(self.track.1.clone())
    }
}

fn load(dir: &Path, artist: &str, title: &str) -> Vec<(u64, String)> {
    for stem in [format!("{artist} - {title}"), title.to_owned()] {
        if stem.len() > 240 || stem.contains(['/', '\\', ':', '\0', '<', '>', '"', '|', '?', '*']) {
            continue;
        }
        let path = dir.join(format!("{stem}.lrc"));
        if !path.is_file() {
            continue;
        }
        let Ok(file) = std::fs::File::open(path) else {
            continue;
        };
        let mut input = String::new();
        if file.take(256 * 1024).read_to_string(&mut input).is_ok() {
            return parse(&input);
        }
    }
    Vec::new()
}

fn parse(input: &str) -> Vec<(u64, String)> {
    let mut lines = Vec::new();
    for line in input.trim_start_matches('\u{feff}').lines() {
        let mut rest = line.trim();
        let mut timestamps = Vec::new();
        while let Some((tag, next)) = rest.strip_prefix('[').and_then(|tag| tag.split_once(']')) {
            rest = next;
            let Some((minutes, seconds)) = tag.split_once(':') else {
                continue;
            };
            let (Ok(minutes), Ok(seconds)) = (minutes.parse::<u32>(), seconds.parse::<f64>())
            else {
                continue;
            };
            if (0.0..60.0).contains(&seconds) && timestamps.len() < 64 {
                timestamps.push(u64::from(minutes) * 60_000 + (seconds * 1000.0).round() as u64);
            }
        }
        let text: String = rest.trim().chars().take(256).collect();
        lines.extend(timestamps.into_iter().map(|ms| (ms, text.clone())));
    }
    lines.sort_by_key(|(ts, _)| *ts);
    lines
}

#[test]
fn lyrics_skip_metadata_and_sort_repeated_timestamps() {
    let lines = parse("\u{feff}[ar:Artist]\n[01:02.3][00:01.05]Hello\n[00:02]世界\n[00:99]bad");
    assert_eq!(
        lines,
        [
            (1050, "Hello".into()),
            (2000, "世界".into()),
            (62300, "Hello".into())
        ]
    );
}
