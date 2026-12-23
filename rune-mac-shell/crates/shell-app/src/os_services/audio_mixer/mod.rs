//! Per-process WASAPI loopback FFT spectrum analyzer & zero-polling per-app audio session mixer.
//!
//! Confined strictly under `shell-app/src/os_services/` per workspace Gate 23. All exported
//! types are pure-Rust DTOs free of `windows::*` handles.

pub mod process;
pub mod sessions;
pub mod visualizer;

#[allow(unused_imports)]
pub use process::{exe_display_name, process_for_aumid};
#[allow(unused_imports)]
pub use sessions::{AudioMixerState, AudioSessionSnapshot, AudioSessionWatcher};
#[allow(unused_imports)]
pub use visualizer::{AUDIO_SPECTRUM_BANDS, ProcessAudioVisualizer, SpectrumAnalyzer};
