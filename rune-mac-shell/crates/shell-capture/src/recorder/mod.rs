pub mod audio;
pub mod gif;
pub mod mp4;

pub use audio::{AUDIO_BITS_PER_SAMPLE, AUDIO_CHANNELS, AUDIO_SAMPLE_RATE, AudioCapturer, AudioSource, mix_pcm16_into};
pub use gif::{GifRecorder, RecordConfig, RecordFormat};
pub use mp4::{Mp4Recorder, bgra_to_nv12};
