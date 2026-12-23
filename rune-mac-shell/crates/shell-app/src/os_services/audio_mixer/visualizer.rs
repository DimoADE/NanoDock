//! Per-process WASAPI loopback capture & zero-dependency Radix-2 1024-pt FFT spectrum analyzer.
//!
//! Captures audio exclusively from the active media player's process tree
//! (`PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE`), folds the spectrum into 4 log-spaced
//! bars (`[60, 250, 1000, 4000, 12000] Hz`), and automatically hands back to synthetic bars if
//! capture fails or yields digital silence for 2 seconds (e.g. DRM / exclusive-mode audio).
//! Audio PCM never leaves process memory.
//!
//! Adapted from ReUI (`MIT OR Apache-2.0`) with a pure-Rust zero-dependency Radix-2 FFT.

use std::f32::consts::TAU;
use std::mem::ManuallyDrop;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    AUDCLNT_STREAMFLAGS_LOOPBACK, AUDIOCLIENT_ACTIVATION_PARAMS,
    AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
    AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation,
    IActivateAudioInterfaceCompletionHandler, IActivateAudioInterfaceCompletionHandler_Impl,
    IAudioCaptureClient, IAudioClient, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
    VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX,
};
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
};
use windows::Win32::System::Com::BLOB;
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::{HRESULT, Interface, Ref, Result, implement};

use crate::os_services::thread_pool::MtaComGuard;

pub const AUDIO_SPECTRUM_BANDS: usize = 4;
const SAMPLE_RATE: u32 = 48_000;
const CHANNELS: usize = 2;
/// Power-of-two FFT window (~21.3 ms at 48 kHz, ~46.9 Hz per bin).
const FFT_WINDOW: usize = 1024;
/// Analysis hop (60 Hz update cadence).
const FFT_HOP: usize = 800;
/// Log-spaced band edges in Hz: bass, low mids, high mids, presence.
const BAND_EDGES_HZ: [f32; AUDIO_SPECTRUM_BANDS + 1] = [60.0, 250.0, 1_000.0, 4_000.0, 12_000.0];
/// Perceptual tilt lifting upper bands so all 4 bars move musically.
const TILT_DB: [f32; AUDIO_SPECTRUM_BANDS] = [0.0, 4.0, 8.0, 12.0];
const FLOOR_DB: f32 = -60.0;
const CEIL_DB: f32 = -12.0;
const SILENT_EPS: f32 = 1e-5;
const SILENCE_LIMIT: Duration = Duration::from_secs(2);
/// Fast attack (18 ms), smooth release (110 ms) time constants.
const ATTACK_MS: f32 = 18.0;
const RELEASE_MS: f32 = 110.0;
const POLL_MS: u32 = 100;
const ACTIVATE_TIMEOUT_MS: u32 = 3_000;

/// Zero-dependency in-place Radix-2 Cooley-Tukey FFT (`re.len() == im.len() == 2^k`).
fn fft_radix2_in_place(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    debug_assert_eq!(n, im.len());
    debug_assert!(n.is_power_of_two());

    // Bit-reversal permutation.
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }

    // Iterative butterfly stages.
    let mut len = 2usize;
    while len <= n {
        let half = len >> 1;
        let angle = -TAU / len as f32;
        let (wlen_sin, wlen_cos) = angle.sin_cos();
        for start in (0..n).step_by(len) {
            let (mut wr, mut wi) = (1.0_f32, 0.0_f32);
            for k in 0..half {
                let u_idx = start + k;
                let v_idx = u_idx + half;
                let vr = re[v_idx] * wr - im[v_idx] * wi;
                let vi = re[v_idx] * wi + im[v_idx] * wr;
                let ur = re[u_idx];
                let ui = im[u_idx];
                re[u_idx] = ur + vr;
                im[u_idx] = ui + vi;
                re[v_idx] = ur - vr;
                im[v_idx] = ui - vi;
                let next_wr = wr * wlen_cos - wi * wlen_sin;
                wi = wr * wlen_sin + wi * wlen_cos;
                wr = next_wr;
            }
        }
        len <<= 1;
    }
}

/// Folds mono 48 kHz PCM into 4 smoothed dBFS-normalized spectrum bar levels (`0.0..=1.0`).
pub struct SpectrumAnalyzer {
    window: Vec<f32>,
    history: Vec<f32>,
    head: usize,
    fresh: usize,
    re: Vec<f32>,
    im: Vec<f32>,
    bins: [Range<usize>; AUDIO_SPECTRUM_BANDS],
    pub levels: [f32; AUDIO_SPECTRUM_BANDS],
    silent_frames: Option<usize>,
}

impl Default for SpectrumAnalyzer {
    fn default() -> Self {
        let hz_per_bin = SAMPLE_RATE as f32 / FFT_WINDOW as f32;
        let bin = |hz: f32| ((hz / hz_per_bin).ceil() as usize).min(FFT_WINDOW / 2);
        let bins = std::array::from_fn(|b| bin(BAND_EDGES_HZ[b])..bin(BAND_EDGES_HZ[b + 1]));
        let window = (0..FFT_WINDOW)
            .map(|i| 0.5 - 0.5 * (TAU * i as f32 / FFT_WINDOW as f32).cos())
            .collect();
        Self {
            window,
            history: vec![0.0; FFT_WINDOW],
            head: 0,
            fresh: 0,
            re: vec![0.0; FFT_WINDOW],
            im: vec![0.0; FFT_WINDOW],
            bins,
            levels: [0.0; AUDIO_SPECTRUM_BANDS],
            silent_frames: None,
        }
    }
}

impl SpectrumAnalyzer {
    /// Pushes mono PCM samples; runs FFT analysis every [`FFT_HOP`] samples.
    pub fn push(&mut self, samples: &[f32]) {
        for &s in samples {
            self.history[self.head] = s;
            self.head = (self.head + 1) % FFT_WINDOW;
            self.silent_frames = match self.silent_frames {
                _ if s.abs() > SILENT_EPS => Some(0),
                Some(n) => Some(n.saturating_add(1)),
                None => None,
            };
            self.fresh += 1;
            if self.fresh >= FFT_HOP {
                self.fresh = 0;
                self.analyse();
            }
        }
    }

    /// Returns `true` if audible samples arrived within [`SILENCE_LIMIT`].
    pub fn audible(&self) -> bool {
        let limit_frames = SILENCE_LIMIT.as_millis() as u64 * u64::from(SAMPLE_RATE) / 1000;
        self.silent_frames
            .is_some_and(|n| (n as u64) < limit_frames)
    }

    fn analyse(&mut self) {
        let (newer, older) = self.history.split_at(self.head);
        for ((dst, &sample), &w) in self
            .re
            .iter_mut()
            .zip(older.iter().chain(newer))
            .zip(&self.window)
        {
            *dst = sample * w;
        }
        self.im.fill(0.0);
        fft_radix2_in_place(&mut self.re, &mut self.im);

        // A full-scale sine wave peaks at FFT_WINDOW / 4 through a Hann window (0 dBFS).
        let norm = 4.0 / FFT_WINDOW as f32;
        let dt_ms = FFT_HOP as f32 / SAMPLE_RATE as f32 * 1000.0;
        for (b, range) in self.bins.iter().enumerate() {
            let mut power = 0.0_f32;
            for k in range.clone() {
                let mr = self.re[k] * norm;
                let mi = self.im[k] * norm;
                power += mr * mr + mi * mi;
            }
            let db = 10.0 * power.max(1e-12).log10() + TILT_DB[b];
            let target = ((db - FLOOR_DB) / (CEIL_DB - FLOOR_DB)).clamp(0.0, 1.0);
            let tau = if target > self.levels[b] {
                ATTACK_MS
            } else {
                RELEASE_MS
            };
            self.levels[b] += (target - self.levels[b]) * (1.0 - (-dt_ms / tau).exp());
        }
    }
}

#[derive(Default)]
struct PublishedLevels {
    levels: [f32; AUDIO_SPECTRUM_BANDS],
    audible: bool,
    updated_at: Option<Instant>,
}

#[derive(Default)]
struct CaptureShared {
    stop: AtomicBool,
    latest: Mutex<PublishedLevels>,
}

struct ActiveCapture {
    pid: u32,
    shared: Arc<CaptureShared>,
    worker: Option<JoinHandle<()>>,
}

impl Drop for ActiveCapture {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        // Detach without blocking the UI thread; worker terminates within POLL_MS.
        let _ = self.worker.take();
    }
}

/// Manages optional per-process loopback capture for the currently playing media app.
#[derive(Default)]
pub struct ProcessAudioVisualizer {
    capture: Option<ActiveCapture>,
}

impl ProcessAudioVisualizer {
    /// Follows `pid` (`Some(pid)` starts/switches capture; `None` stops immediately with 0 threads).
    pub fn follow(&mut self, pid: Option<u32>) {
        if self.capture.as_ref().map(|c| c.pid) == pid {
            return;
        }
        self.capture = None;
        let Some(pid) = pid.filter(|&p| p != 0) else {
            return;
        };
        let shared = Arc::new(CaptureShared::default());
        let worker_shared = Arc::clone(&shared);
        let worker = thread::Builder::new()
            .name("nanodock-audio-fft".to_owned())
            .spawn(move || {
                let _ = run_process_loopback(pid, &worker_shared);
            })
            .ok();
        if let Some(worker) = worker {
            self.capture = Some(ActiveCapture {
                pid,
                shared,
                worker: Some(worker),
            });
        }
    }

    /// Returns `true` while a capture thread is attached to a playing process.
    pub fn is_capturing(&self) -> bool {
        self.capture.is_some()
    }

    /// Returns live 4-band FFT levels, or `None` when silent/unavailable (fallback to synthetic).
    pub fn live_levels(&self) -> Option<[f32; AUDIO_SPECTRUM_BANDS]> {
        let cap = self.capture.as_ref()?;
        let guard = cap
            .shared
            .latest
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let fresh = guard
            .updated_at
            .is_some_and(|t| t.elapsed() < SILENCE_LIMIT);
        (guard.audible && fresh).then_some(guard.levels)
    }
}

struct WinEvent(HANDLE);

unsafe impl Send for WinEvent {}
unsafe impl Sync for WinEvent {}

impl WinEvent {
    fn new() -> Result<Arc<Self>> {
        let handle = unsafe { CreateEventW(None, false, false, None)? };
        Ok(Arc::new(Self(handle)))
    }

    fn wait(&self, ms: u32) -> bool {
        unsafe { WaitForSingleObject(self.0, ms) == WAIT_OBJECT_0 }
    }
}

impl Drop for WinEvent {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct ActivationDone(Arc<WinEvent>);

impl IActivateAudioInterfaceCompletionHandler_Impl for ActivationDone_Impl {
    fn ActivateCompleted(&self, _: Ref<'_, IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
        unsafe { SetEvent(self.0.0) }
    }
}

fn activate_process_loopback(pid: u32) -> Result<IAudioClient> {
    let params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    };
    // Stack-backed VT_BLOB must NEVER be passed to PropVariantClear (which frees via CoTaskMemFree).
    let blob = ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                Anonymous: PROPVARIANT_0_0_0 {
                    blob: BLOB {
                        cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
                        pBlobData: (&params as *const AUDIOCLIENT_ACTIVATION_PARAMS)
                            .cast::<u8>()
                            .cast_mut(),
                    },
                },
                ..Default::default()
            }),
        },
    });
    let done = WinEvent::new()?;
    let handler: IActivateAudioInterfaceCompletionHandler =
        ActivationDone(Arc::clone(&done)).into();
    unsafe {
        let op = ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&*blob),
            &handler,
        )?;
        if !done.wait(ACTIVATE_TIMEOUT_MS) {
            return Err(windows::core::Error::from_hresult(HRESULT::from_win32(
                1460,
            )));
        }
        let (mut hr, mut iface) = (HRESULT(0), None);
        op.GetActivateResult(&mut hr, &mut iface)?;
        hr.ok()?;
        iface
            .ok_or_else(windows::core::Error::empty)?
            .cast::<IAudioClient>()
    }
}

fn run_process_loopback(pid: u32, shared: &CaptureShared) -> Result<()> {
    let _com = MtaComGuard::enter();
    let client = activate_process_loopback(pid)?;
    let format = WAVEFORMATEX {
        wFormatTag: 3, // WAVE_FORMAT_IEEE_FLOAT
        nChannels: CHANNELS as u16,
        nSamplesPerSec: SAMPLE_RATE,
        nAvgBytesPerSec: SAMPLE_RATE * (CHANNELS * 4) as u32,
        nBlockAlign: (CHANNELS * 4) as u16,
        wBitsPerSample: 32,
        cbSize: 0,
    };
    let ready = WinEvent::new()?;
    let reader: IAudioCaptureClient = unsafe {
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
            200_000,
            0,
            &format,
            None,
        )?;
        client.SetEventHandle(ready.0)?;
        let reader: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        reader
    };
    let mut analyzer = SpectrumAnalyzer::default();
    let mut mono = Vec::with_capacity(4096);
    while !shared.stop.load(Ordering::Acquire) {
        ready.wait(POLL_MS);
        let mut received_packets = false;
        unsafe {
            while reader.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0u32, 0u32);
                reader.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                mono.clear();
                if flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 || data.is_null() {
                    mono.resize(frames as usize, 0.0);
                } else {
                    let samples =
                        std::slice::from_raw_parts(data.cast::<f32>(), frames as usize * CHANNELS);
                    mono.extend(
                        samples
                            .as_chunks::<CHANNELS>()
                            .0
                            .iter()
                            .map(|f| (f[0] + f[1]) * 0.5),
                    );
                }
                reader.ReleaseBuffer(frames)?;
                if !mono.is_empty() {
                    received_packets = true;
                    analyzer.push(&mono);
                }
            }
        }
        let mut latest = shared
            .latest
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if received_packets {
            latest.updated_at = Some(Instant::now());
        }
        latest.levels = analyzer.levels;
        latest.audible = analyzer.audible();
    }
    let _ = unsafe { client.Stop() };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn levels_for_sine(hz: f32, amp: f32) -> [f32; AUDIO_SPECTRUM_BANDS] {
        let mut analyzer = SpectrumAnalyzer::default();
        let samples: Vec<f32> = (0..SAMPLE_RATE / 2)
            .map(|i| amp * (TAU * hz * i as f32 / SAMPLE_RATE as f32).sin())
            .collect();
        analyzer.push(&samples);
        assert!(analyzer.audible());
        analyzer.levels
    }

    #[test]
    fn sine_tones_light_their_own_frequency_band() {
        for (hz, expected_band) in [(100.0, 0), (500.0, 1), (2_000.0, 2), (8_000.0, 3)] {
            let levels = levels_for_sine(hz, 0.5);
            let loudest = (0..AUDIO_SPECTRUM_BANDS)
                .max_by(|&a, &b| levels[a].total_cmp(&levels[b]))
                .unwrap();
            assert_eq!(loudest, expected_band, "{hz} Hz: {levels:?}");
            assert!(levels[expected_band] > 0.85, "{hz} Hz: {levels:?}");
            for (b, lvl) in levels.iter().enumerate().filter(|(b, _)| *b != expected_band) {
                assert!(*lvl < 0.5, "{hz} Hz leaked into band {b}: {levels:?}");
            }
        }
    }

    #[test]
    fn fast_attack_slow_release_and_silence_handoff() {
        let mut analyzer = SpectrumAnalyzer::default();
        let tone: Vec<f32> = (0..FFT_HOP * 3)
            .map(|i| 0.5 * (TAU * 100.0 * i as f32 / SAMPLE_RATE as f32).sin())
            .collect();
        analyzer.push(&tone);
        assert!(analyzer.levels[0] > 0.8);
        let peak = analyzer.levels[0];
        analyzer.push(&vec![0.0; FFT_HOP * 3]);
        assert!(analyzer.levels[0] > peak * 0.4 && analyzer.levels[0] < peak);

        analyzer.push(&vec![0.0; SAMPLE_RATE as usize * 2 + 16]);
        assert!(!analyzer.audible());
    }
}
