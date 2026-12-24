use std::sync::{Weak, mpsc};
use std::time::{Duration, Instant};

use shell_sysmon::SystemThermalProbe;
use shell_ui::menubar::StatusCapsules;
use shell_win32::ShellSettings;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Threading::GetSystemTimes;

use super::{MtaComGuard, ShellRuntime, ime::query_live_ime_snapshot};
use crate::os_services::throughput::sample_physical_network_kbps;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct Options {
    network: bool,
    cpu: bool,
    memory: bool,
    temperature: bool,
    ime: bool,
    lyrics: bool,
    island_network: bool,
    island_lyrics: bool,
}

impl From<&ShellSettings> for Options {
    fn from(settings: &ShellSettings) -> Self {
        let island = &settings.preferences.island;
        Self {
            network: settings.show_network_speed,
            cpu: settings.preferences.hardware && settings.show_cpu,
            memory: settings.preferences.hardware && settings.show_memory,
            temperature: settings.preferences.hardware && settings.show_temperature,
            ime: settings.show_ime,
            lyrics: settings.preferences.media && settings.show_lyrics,
            island_network: island.enabled && island.show_network_speed,
            island_lyrics: island.enabled && island.show_media_lyrics,
        }
    }
}

impl Options {
    fn interval(self) -> Option<Duration> {
        if self.ime || self.lyrics || self.island_lyrics {
            Some(Duration::from_millis(500))
        } else if self.network || self.island_network || self.cpu || self.memory {
            Some(Duration::from_secs(1))
        } else if self.temperature {
            Some(Duration::from_secs(3))
        } else {
            None
        }
    }
}

#[derive(Default)]
struct CpuDeltaSampler {
    prev: Option<(u64, u64, u64)>,
}

impl CpuDeltaSampler {
    fn sample_percent(&mut self) -> Option<u8> {
        let mut idle = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        if unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.is_err() {
            return None;
        }
        let cur = (
            filetime_to_u64(idle),
            filetime_to_u64(kernel),
            filetime_to_u64(user),
        );
        let pct = self.prev.and_then(|(p_idle, p_kernel, p_user)| {
            let d_idle = cur.0.saturating_sub(p_idle);
            let d_kernel = cur.1.saturating_sub(p_kernel);
            let d_user = cur.2.saturating_sub(p_user);
            let total = d_kernel.saturating_add(d_user);
            if total == 0 {
                None
            } else {
                let busy = total.saturating_sub(d_idle);
                Some(((busy as f64 / total as f64) * 100.0).clamp(0.0, 100.0).round() as u8)
            }
        });
        self.prev = Some(cur);
        pct
    }
}

#[inline]
fn filetime_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

pub(super) fn worker(runtime: Weak<ShellRuntime>, rx: mpsc::Receiver<Options>) {
    let _com = MtaComGuard::enter();
    let mut options = Options::default();
    let mut next_thermal = Instant::now();
    let mut next_metrics = Instant::now();
    let mut values = StatusCapsules::default();
    let mut lyrics = super::lyrics::Lyrics::default();
    let mut thermal_probe = SystemThermalProbe::new();
    let mut cpu_sampler = CpuDeltaSampler::default();
    let mut fast_cpu_warmup = false;
    let mut last_island_lyric: Option<Option<String>> = None;
    let mut last_island_network: Option<(u32, u32)> = None;
    let mut last_media_playing = false;
    loop {
        let wait_delay = if fast_cpu_warmup && options.cpu {
            Some(Duration::from_millis(250))
        } else if options.island_lyrics && !options.ime && !options.lyrics && !last_media_playing {
            // Do not elevate the global status thread to 2 Hz when NanoIsland lyrics are enabled
            // but no media is actively playing.
            Options {
                island_lyrics: false,
                ..options
            }
            .interval()
            .or(Some(Duration::from_secs(2)))
        } else {
            options.interval()
        };
        let message = match wait_delay {
            Some(delay) => match rx.recv_timeout(delay) {
                Ok(message) => Some(message),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            },
            None => match rx.recv() {
                Ok(message) => Some(message),
                Err(_) => break,
            },
        };
        if let Some(config) = message {
            if options == config {
                continue;
            }
            let prev = options;
            options = config;
            if !options.network {
                values.network = None;
            }
            if !options.cpu {
                values.cpu = None;
                fast_cpu_warmup = false;
            }
            if !options.memory {
                values.memory = None;
            }
            if !options.temperature {
                values.temperature = None;
                values.temperature_unavailable = false;
            }
            if !options.ime {
                values.ime = None;
            }
            if !options.lyrics {
                values.lyrics = None;
            }
            if !options.lyrics && !options.island_lyrics {
                lyrics = Default::default();
                last_media_playing = false;
            }
            if !options.island_lyrics {
                last_island_lyric = None;
            }
            if !options.island_network {
                last_island_network = None;
            }
            let now = Instant::now();
            if ((options.network || options.island_network)
                && !(prev.network || prev.island_network))
                || (options.cpu && !prev.cpu)
                || (options.memory && !prev.memory)
            {
                next_metrics = now;
            }
            if options.temperature && !prev.temperature {
                next_thermal = now;
            }
        }
        let Some(runtime) = runtime.upgrade() else {
            break;
        };
        if options.ime {
            let fg_fallback = runtime.active_foreground_target_hwnd().unwrap_or(0);
            let snap = query_live_ime_snapshot(fg_fallback);
            if snap.capsule_label.is_some() || !snap.profiles.is_empty() {
                values.ime = snap.capsule_label.clone();
            }
            let ime_changed = {
                let mut slot = runtime
                    .finder
                    .ime_snapshot
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                let dirty = *slot != snap;
                if dirty {
                    *slot = snap.clone();
                }
                dirty
            };
            if ime_changed && runtime.is_ime_popover_open() {
                let locale = runtime.locale();
                let glass_tinted = runtime
                    .settings_store
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .settings()
                    .glass_style
                    == shell_win32::dock_store::GlassStyle::Tinted;
                let next_ime = snap.to_popover_state(locale, glass_tinted);
                runtime.popover_handle.update(move |state, _| {
                    state.update_ime_popover(next_ime);
                });
            }
        }
        if options.lyrics || options.island_lyrics {
            let line = lyrics.current(&runtime);
            last_media_playing = line.is_some();
            if options.lyrics {
                values.lyrics = line.clone();
            }
            if options.island_lyrics && last_island_lyric.as_ref() != Some(&line) {
                last_island_lyric = Some(line.clone());
                runtime.push_island_lyric(line);
            }
        }
        let now = Instant::now();
        if options.temperature && now >= next_thermal {
            match thermal_probe.sample() {
                Some(reading) => {
                    values.temperature = Some(reading.celsius.round() as i32);
                    values.temperature_unavailable = false;
                }
                None => {
                    values.temperature = None;
                    values.temperature_unavailable = true;
                }
            }
            next_thermal = now + Duration::from_secs(3);
        }
        if now >= next_metrics || (fast_cpu_warmup && options.cpu) {
            if (options.network || options.island_network) && now >= next_metrics {
                let (rx, tx) = sample_physical_network_kbps();
                if options.network {
                    values.network = Some(format!("↓{} ↑{}", speed(rx), speed(tx)));
                }
                if options.island_network && last_island_network != Some((rx, tx)) {
                    last_island_network = Some((rx, tx));
                    runtime.push_island_network(rx as f32, tx as f32);
                }
            }
            if options.cpu {
                match cpu_sampler.sample_percent() {
                    Some(cpu) => {
                        values.cpu = Some(cpu);
                        fast_cpu_warmup = false;
                    }
                    None => {
                        fast_cpu_warmup = values.cpu.is_none();
                    }
                }
            }
            if options.memory && now >= next_metrics {
                    values.memory = shell_win32::sample_memory_percent_only();
            }
            if now >= next_metrics {
                next_metrics = now + Duration::from_secs(1);
            }
        }
        {
            let mut previous = runtime
                .finder
                .status
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if *previous == values {
                continue;
            }
            previous.clone_from(&values);
        }
        let current = values.clone();
        runtime.broadcast_to_all_menubars_if(move |state| {
            state.status_capsules.clone_from(&current);
            true
        });
        runtime.wake_all_menubar_surfaces();
    }
}

fn speed(kib: u32) -> String {
    if kib < 1024 {
        format!("{kib} KiB/s")
    } else if kib < 1024 * 1024 {
        format!("{:.1} MiB/s", f64::from(kib) / 1024.0)
    } else {
        format!("{:.1} GiB/s", f64::from(kib) / (1024.0 * 1024.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_disabled_has_no_clock() {
        assert_eq!(Options::default().interval(), None);
        assert_eq!(
            Options {
                network: true,
                ..Default::default()
            }
            .interval(),
            Some(Duration::from_secs(1))
        );
        assert_eq!(
            Options {
                temperature: true,
                ..Default::default()
            }
            .interval(),
            Some(Duration::from_secs(3))
        );
    }

    #[test]
    fn throughput_formats_binary_units() {
        assert_eq!(speed(0), "0 KiB/s");
        assert_eq!(speed(1023), "1023 KiB/s");
        assert_eq!(speed(1536), "1.5 MiB/s");
        assert_eq!(speed(1024 * 1024), "1.0 GiB/s");
    }
}
