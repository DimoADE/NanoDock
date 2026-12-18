//! Windows Media Foundation native H.264 (+ AAC) streaming MP4 recorder ported from RustPin
//! (`rustpin-recorder/src/mp4.rs`) and adapted to `windows 0.62`.

use std::io;
use std::path::Path;

use windows::Win32::Media::MediaFoundation::{
    IMFSinkWriter, MF_MT_ALL_SAMPLES_INDEPENDENT, MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
    MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS,
    MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE,
    MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_MPEG2_PROFILE, MF_MT_PIXEL_ASPECT_RATIO,
    MF_MT_SUBTYPE, MF_VERSION, MFAudioFormat_AAC, MFAudioFormat_PCM, MFCreateMediaType,
    MFCreateMemoryBuffer, MFCreateSample, MFCreateSinkWriterFromURL, MFMediaType_Audio,
    MFMediaType_Video, MFSTARTUP_NOSOCKET, MFShutdown, MFStartup, MFVideoFormat_H264,
    MFVideoFormat_NV12, MFVideoInterlace_Progressive,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows_core::HSTRING;

use super::audio::{
    AUDIO_BITS_PER_SAMPLE, AUDIO_CHANNELS, AUDIO_SAMPLE_RATE, AudioCapturer, AudioSource,
};

const H264_PROFILE_MAIN: u32 = 77;
const HNS_PER_MS: i64 = 10_000;
const HNS_PER_SEC: i64 = 10_000_000;

#[inline]
const fn pack_u64(high: u32, low: u32) -> u64 {
    ((high as u64) << 32) | (low as u64)
}

#[inline]
fn rgb_to_y_bt601(r: i32, g: i32, b: i32) -> u8 {
    (((66 * r + 129 * g + 25 * b + 128) >> 8) + 16).clamp(16, 235) as u8
}

/// Converts top-down BGRA8 pixels to BT.601 NV12 (YUV 4:2:0) in a single 2x2-blocked pass
/// for Media Foundation H.264 encoding.
pub fn bgra_to_nv12(
    bgra: &[u8],
    src_w: usize,
    src_h: usize,
    dst_w: usize,
    dst_h: usize,
    nv12: &mut [u8],
) {
    let y_plane_len = dst_w * dst_h;
    debug_assert!(nv12.len() >= y_plane_len + y_plane_len / 2);
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return;
    }

    let (y_plane, uv_plane) = nv12.split_at_mut(y_plane_len);
    let src_stride = src_w * 4;

    // Fast path: even destination dimensions within source bounds — zero inner clamping or bounds checks.
    if dst_w <= src_w && dst_h <= src_h && dst_w.is_multiple_of(2) && dst_h.is_multiple_of(2) {
        let row_bytes = dst_w * 4;
        for pair_y in 0..(dst_h / 2) {
            let y = pair_y * 2;
            let s0 = &bgra[y * src_stride..y * src_stride + row_bytes];
            let s1 = &bgra[(y + 1) * src_stride..(y + 1) * src_stride + row_bytes];
            let (y0, y1) = y_plane[y * dst_w..(y + 2) * dst_w].split_at_mut(dst_w);
            let uv = &mut uv_plane[pair_y * dst_w..(pair_y + 1) * dst_w];

            for ((((p0, p1), dy0), dy1), duv) in s0
                .as_chunks::<8>()
                .0
                .iter()
                .zip(s1.as_chunks::<8>().0.iter())
                .zip(y0.as_chunks_mut::<2>().0.iter_mut())
                .zip(y1.as_chunks_mut::<2>().0.iter_mut())
                .zip(uv.as_chunks_mut::<2>().0.iter_mut())
            {
                let b00 = i32::from(p0[0]);
                let g00 = i32::from(p0[1]);
                let r00 = i32::from(p0[2]);
                let b01 = i32::from(p0[4]);
                let g01 = i32::from(p0[5]);
                let r01 = i32::from(p0[6]);

                let b10 = i32::from(p1[0]);
                let g10 = i32::from(p1[1]);
                let r10 = i32::from(p1[2]);
                let b11 = i32::from(p1[4]);
                let g11 = i32::from(p1[5]);
                let r11 = i32::from(p1[6]);

                dy0[0] = rgb_to_y_bt601(r00, g00, b00);
                dy0[1] = rgb_to_y_bt601(r01, g01, b01);
                dy1[0] = rgb_to_y_bt601(r10, g10, b10);
                dy1[1] = rgb_to_y_bt601(r11, g11, b11);

                let r = (r00 + r01 + r10 + r11) >> 2;
                let g = (g00 + g01 + g10 + g11) >> 2;
                let b = (b00 + b01 + b10 + b11) >> 2;
                let u = ((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128;
                let v = ((112 * r - 94 * g - 18 * b + 128) >> 8) + 128;
                duv[0] = u.clamp(16, 240) as u8;
                duv[1] = v.clamp(16, 240) as u8;
            }
        }
        return;
    }

    // General single-pass 2x2 path with edge clamping for mismatched or odd dimensions.
    for y in (0..dst_h).step_by(2) {
        let sy0 = y.min(src_h - 1);
        let sy1 = (y + 1).min(src_h - 1);
        let row0 = sy0 * src_stride;
        let row1 = sy1 * src_stride;
        let y_row0 = y * dst_w;
        let has_y1 = y + 1 < dst_h;
        let y_row1 = (y + 1) * dst_w;
        let uv_row = (y / 2) * dst_w;

        for x in (0..dst_w).step_by(2) {
            let sx0 = x.min(src_w - 1);
            let sx1 = (x + 1).min(src_w - 1);
            let o00 = row0 + sx0 * 4;
            let o01 = row0 + sx1 * 4;
            let o10 = row1 + sx0 * 4;
            let o11 = row1 + sx1 * 4;

            let (b00, g00, r00) = (
                i32::from(bgra[o00]),
                i32::from(bgra[o00 + 1]),
                i32::from(bgra[o00 + 2]),
            );
            let (b01, g01, r01) = (
                i32::from(bgra[o01]),
                i32::from(bgra[o01 + 1]),
                i32::from(bgra[o01 + 2]),
            );
            let (b10, g10, r10) = (
                i32::from(bgra[o10]),
                i32::from(bgra[o10 + 1]),
                i32::from(bgra[o10 + 2]),
            );
            let (b11, g11, r11) = (
                i32::from(bgra[o11]),
                i32::from(bgra[o11 + 1]),
                i32::from(bgra[o11 + 2]),
            );

            y_plane[y_row0 + x] = rgb_to_y_bt601(r00, g00, b00);
            if x + 1 < dst_w {
                y_plane[y_row0 + x + 1] = rgb_to_y_bt601(r01, g01, b01);
            }
            if has_y1 {
                y_plane[y_row1 + x] = rgb_to_y_bt601(r10, g10, b10);
                if x + 1 < dst_w {
                    y_plane[y_row1 + x + 1] = rgb_to_y_bt601(r11, g11, b11);
                }
            }

            if uv_row + x + 1 < uv_plane.len() {
                let r = (r00 + r01 + r10 + r11) >> 2;
                let g = (g00 + g01 + g10 + g11) >> 2;
                let b = (b00 + b01 + b10 + b11) >> 2;
                let u = ((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128;
                let v = ((112 * r - 94 * g - 18 * b + 128) >> 8) + 128;
                uv_plane[uv_row + x] = u.clamp(16, 240) as u8;
                uv_plane[uv_row + x + 1] = v.clamp(16, 240) as u8;
            }
        }
    }
}

/// Native Windows Media Foundation H.264 + AAC streaming MP4 recorder (zero external dependencies).
pub struct Mp4Recorder {
    writer: Option<IMFSinkWriter>,
    video_stream: u32,
    audio_stream: Option<u32>,
    audio_capturer: Option<AudioCapturer>,
    width: u32,
    height: u32,
    nv12_buf: Vec<u8>,
    video_pts_hns: i64,
    audio_frames_written: i64,
    frame_count: usize,
    com_initialized: bool,
    mf_started: bool,
}

impl Mp4Recorder {
    /// Creates a streaming H.264 (+ optional WASAPI AAC) MP4 writer at `path`.
    pub fn create(
        path: &Path,
        width: u32,
        height: u32,
        fps: u32,
        audio_source: AudioSource,
    ) -> io::Result<Self> {
        let enc_w = (width & !1).max(2);
        let enc_h = (height & !1).max(2);
        let fps = fps.clamp(5, 60);

        unsafe {
            let com_initialized = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            if let Err(err) = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) {
                if com_initialized {
                    CoUninitialize();
                }
                return Err(io::Error::other(format!("MFStartup failed: {err}")));
            }

            match Self::init_writer(path, enc_w, enc_h, fps, audio_source) {
                Ok((writer, video_stream, audio_stream, audio_capturer)) => Ok(Self {
                    writer: Some(writer),
                    video_stream,
                    audio_stream,
                    audio_capturer,
                    width: enc_w,
                    height: enc_h,
                    nv12_buf: vec![0u8; (enc_w as usize) * (enc_h as usize) * 3 / 2],
                    video_pts_hns: 0,
                    audio_frames_written: 0,
                    frame_count: 0,
                    com_initialized,
                    mf_started: true,
                }),
                Err(err) => {
                    let _ = MFShutdown();
                    if com_initialized {
                        CoUninitialize();
                    }
                    Err(err)
                }
            }
        }
    }

    unsafe fn init_writer(
        path: &Path,
        width: u32,
        height: u32,
        fps: u32,
        audio_source: AudioSource,
    ) -> io::Result<(IMFSinkWriter, u32, Option<u32>, Option<AudioCapturer>)> {
        let url = HSTRING::from(path.as_os_str());
        let writer = unsafe { MFCreateSinkWriterFromURL(&url, None, None) }
            .map_err(|e| io::Error::other(format!("MFCreateSinkWriterFromURL failed: {e}")))?;

        let bitrate = ((u64::from(width) * u64::from(height) * u64::from(fps)) / 4)
            .clamp(1_500_000, 12_000_000) as u32;
        let out_video = unsafe { MFCreateMediaType() }
            .map_err(|e| io::Error::other(format!("MFCreateMediaType failed: {e}")))?;
        unsafe {
            out_video
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .and_then(|()| out_video.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264))
                .and_then(|()| out_video.SetUINT32(&MF_MT_AVG_BITRATE, bitrate))
                .and_then(|()| {
                    out_video.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                })
                .and_then(|()| out_video.SetUINT64(&MF_MT_FRAME_SIZE, pack_u64(width, height)))
                .and_then(|()| out_video.SetUINT64(&MF_MT_FRAME_RATE, pack_u64(fps, 1)))
                .and_then(|()| out_video.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u64(1, 1)))
                .and_then(|()| out_video.SetUINT32(&MF_MT_MPEG2_PROFILE, H264_PROFILE_MAIN))
        }
        .map_err(|e| io::Error::other(format!("config H.264 output type failed: {e}")))?;
        let video_stream = unsafe { writer.AddStream(&out_video) }
            .map_err(|e| io::Error::other(format!("AddStream(H.264) failed: {e}")))?;

        let in_video = unsafe { MFCreateMediaType() }
            .map_err(|e| io::Error::other(format!("MFCreateMediaType(NV12) failed: {e}")))?;
        unsafe {
            in_video
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .and_then(|()| in_video.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12))
                .and_then(|()| {
                    in_video.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
                })
                .and_then(|()| in_video.SetUINT64(&MF_MT_FRAME_SIZE, pack_u64(width, height)))
                .and_then(|()| in_video.SetUINT64(&MF_MT_FRAME_RATE, pack_u64(fps, 1)))
                .and_then(|()| in_video.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u64(1, 1)))
        }
        .map_err(|e| io::Error::other(format!("config NV12 input type failed: {e}")))?;
        unsafe { writer.SetInputMediaType(video_stream, &in_video, None) }
            .map_err(|e| io::Error::other(format!("SetInputMediaType(NV12) failed: {e}")))?;

        let mut audio_stream = None;
        let mut audio_capturer = None;
        if audio_source != AudioSource::None
            && let Some(cap) = AudioCapturer::start(audio_source)
        {
            match unsafe { Self::attach_audio_stream(&writer) } {
                Ok(idx) => {
                    audio_stream = Some(idx);
                    audio_capturer = Some(cap);
                }
                Err(_) => {
                    cap.stop();
                }
            }
        }

        unsafe { writer.BeginWriting() }
            .map_err(|e| io::Error::other(format!("BeginWriting failed: {e}")))?;

        Ok((writer, video_stream, audio_stream, audio_capturer))
    }

    unsafe fn attach_audio_stream(writer: &IMFSinkWriter) -> windows_core::Result<u32> {
        let block_align = u32::from(AUDIO_CHANNELS * (AUDIO_BITS_PER_SAMPLE / 8));
        unsafe {
            let out_audio = MFCreateMediaType()?;
            out_audio.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            out_audio.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
            out_audio.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, u32::from(AUDIO_BITS_PER_SAMPLE))?;
            out_audio.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, AUDIO_SAMPLE_RATE)?;
            out_audio.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, u32::from(AUDIO_CHANNELS))?;
            out_audio.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 16_000)?;
            let stream_idx = writer.AddStream(&out_audio)?;

            let in_audio = MFCreateMediaType()?;
            in_audio.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            in_audio.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
            in_audio.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, u32::from(AUDIO_BITS_PER_SAMPLE))?;
            in_audio.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, AUDIO_SAMPLE_RATE)?;
            in_audio.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, u32::from(AUDIO_CHANNELS))?;
            in_audio.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, block_align)?;
            in_audio.SetUINT32(
                &MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
                AUDIO_SAMPLE_RATE * block_align,
            )?;
            in_audio.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
            writer.SetInputMediaType(stream_idx, &in_audio, None)?;
            Ok(stream_idx)
        }
    }

    #[must_use]
    pub const fn frame_count(&self) -> usize {
        self.frame_count
    }

    #[must_use]
    pub const fn has_audio(&self) -> bool {
        self.audio_stream.is_some()
    }

    pub fn set_paused(&self, paused: bool) {
        if let Some(cap) = &self.audio_capturer {
            cap.set_paused(paused);
        }
    }

    /// Encodes one top-down BGRA8 video frame and flushes pending WASAPI PCM audio.
    pub fn push_bgra_frame(
        &mut self,
        bgra: &[u8],
        src_w: u32,
        src_h: u32,
        duration_ms: u32,
    ) -> io::Result<()> {
        let Some(writer) = &self.writer else {
            return Err(io::Error::other("MP4 writer already finalized"));
        };
        bgra_to_nv12(
            bgra,
            src_w as usize,
            src_h as usize,
            self.width as usize,
            self.height as usize,
            &mut self.nv12_buf,
        );

        let dur_hns = i64::from(duration_ms.clamp(10, 1000)) * HNS_PER_MS;
        unsafe {
            write_mf_buffer(
                writer,
                self.video_stream,
                &self.nv12_buf,
                self.video_pts_hns,
                dur_hns,
            )?;
        }
        self.video_pts_hns += dur_hns;
        self.frame_count += 1;
        self.flush_audio_samples()
    }

    fn flush_audio_samples(&mut self) -> io::Result<()> {
        let (Some(writer), Some(stream_idx), Some(cap)) =
            (&self.writer, self.audio_stream, &self.audio_capturer)
        else {
            return Ok(());
        };
        let pcm_bytes = cap.drain_pcm_bytes();
        if pcm_bytes.is_empty() {
            return Ok(());
        }
        let bytes_per_frame = i64::from(AUDIO_CHANNELS * (AUDIO_BITS_PER_SAMPLE / 8));
        let frames = pcm_bytes.len() as i64 / bytes_per_frame;
        if frames <= 0 {
            return Ok(());
        }
        let pts_hns = self.audio_frames_written * HNS_PER_SEC / i64::from(AUDIO_SAMPLE_RATE);
        let dur_hns = frames * HNS_PER_SEC / i64::from(AUDIO_SAMPLE_RATE);
        unsafe {
            write_mf_buffer(writer, stream_idx, &pcm_bytes, pts_hns, dur_hns)?;
        }
        self.audio_frames_written += frames;
        Ok(())
    }

    /// Drains remaining audio samples and finalizes the MP4 container atomically.
    pub fn finish(mut self) -> io::Result<()> {
        if let Some(cap) = self.audio_capturer.take() {
            let remaining = cap.drain_pcm_bytes();
            cap.stop();
            if !remaining.is_empty()
                && let (Some(writer), Some(stream_idx)) = (&self.writer, self.audio_stream)
            {
                let bytes_per_frame = i64::from(AUDIO_CHANNELS * (AUDIO_BITS_PER_SAMPLE / 8));
                let frames = remaining.len() as i64 / bytes_per_frame;
                if frames > 0 {
                    let pts_hns =
                        self.audio_frames_written * HNS_PER_SEC / i64::from(AUDIO_SAMPLE_RATE);
                    let dur_hns = frames * HNS_PER_SEC / i64::from(AUDIO_SAMPLE_RATE);
                    let _ = unsafe {
                        write_mf_buffer(writer, stream_idx, &remaining, pts_hns, dur_hns)
                    };
                }
            }
        }
        if let Some(writer) = self.writer.take() {
            unsafe {
                writer
                    .Finalize()
                    .map_err(|e| io::Error::other(format!("MP4 Finalize failed: {e}")))?;
            }
        }
        Ok(())
    }
}

impl Drop for Mp4Recorder {
    fn drop(&mut self) {
        self.audio_capturer.take();
        self.writer.take();
        unsafe {
            if self.mf_started {
                let _ = MFShutdown();
                self.mf_started = false;
            }
            if self.com_initialized {
                CoUninitialize();
                self.com_initialized = false;
            }
        }
    }
}

unsafe fn write_mf_buffer(
    writer: &IMFSinkWriter,
    stream_idx: u32,
    data: &[u8],
    pts_hns: i64,
    dur_hns: i64,
) -> io::Result<()> {
    unsafe {
        let buffer = MFCreateMemoryBuffer(data.len() as u32)
            .map_err(|e| io::Error::other(format!("MFCreateMemoryBuffer failed: {e}")))?;
        let mut dst_ptr: *mut u8 = std::ptr::null_mut();
        buffer
            .Lock(&mut dst_ptr, None, None)
            .map_err(|e| io::Error::other(format!("IMFMediaBuffer::Lock failed: {e}")))?;
        std::ptr::copy_nonoverlapping(data.as_ptr(), dst_ptr, data.len());
        buffer
            .Unlock()
            .map_err(|e| io::Error::other(format!("IMFMediaBuffer::Unlock failed: {e}")))?;
        buffer
            .SetCurrentLength(data.len() as u32)
            .map_err(|e| io::Error::other(format!("SetCurrentLength failed: {e}")))?;

        let sample =
            MFCreateSample().map_err(|e| io::Error::other(format!("MFCreateSample failed: {e}")))?;
        sample
            .AddBuffer(&buffer)
            .map_err(|e| io::Error::other(format!("AddBuffer failed: {e}")))?;
        sample
            .SetSampleTime(pts_hns)
            .map_err(|e| io::Error::other(format!("SetSampleTime failed: {e}")))?;
        sample
            .SetSampleDuration(dur_hns)
            .map_err(|e| io::Error::other(format!("SetSampleDuration failed: {e}")))?;

        writer
            .WriteSample(stream_idx, &sample)
            .map_err(|e| io::Error::other(format!("WriteSample failed: {e}")))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bgra_to_nv12_converts_white_and_black_accurately() {
        let white = vec![255u8; 2 * 2 * 4];
        let mut nv12 = vec![0u8; 2 * 2 * 3 / 2];
        bgra_to_nv12(&white, 2, 2, 2, 2, &mut nv12);
        assert_eq!(&nv12[..4], &[235, 235, 235, 235]);
        assert_eq!(&nv12[4..6], &[128, 128]);

        let black = vec![0u8; 2 * 2 * 4];
        bgra_to_nv12(&black, 2, 2, 2, 2, &mut nv12);
        assert_eq!(&nv12[..4], &[16, 16, 16, 16]);
        assert_eq!(&nv12[4..6], &[128, 128]);
    }

    #[test]
    fn single_pass_bgra_to_nv12_matches_two_pass_reference() {
        fn ref_nv12(
            bgra: &[u8],
            src_w: usize,
            src_h: usize,
            dst_w: usize,
            dst_h: usize,
            nv12: &mut [u8],
        ) {
            let y_len = dst_w * dst_h;
            for y in 0..dst_h {
                let sy = y.min(src_h - 1);
                for x in 0..dst_w {
                    let sx = x.min(src_w - 1);
                    let off = (sy * src_w + sx) * 4;
                    let b = i32::from(bgra[off]);
                    let g = i32::from(bgra[off + 1]);
                    let r = i32::from(bgra[off + 2]);
                    nv12[y * dst_w + x] = (((66 * r + 129 * g + 25 * b + 128) >> 8) + 16)
                        .clamp(16, 235) as u8;
                }
            }
            for y in (0..dst_h).step_by(2) {
                let sy0 = y.min(src_h - 1);
                let sy1 = (y + 1).min(src_h - 1);
                for x in (0..dst_w).step_by(2) {
                    let sx0 = x.min(src_w - 1);
                    let sx1 = (x + 1).min(src_w - 1);
                    let mut r = 0i32;
                    let mut g = 0i32;
                    let mut b = 0i32;
                    for (sy, sx) in [(sy0, sx0), (sy0, sx1), (sy1, sx0), (sy1, sx1)] {
                        let off = (sy * src_w + sx) * 4;
                        b += i32::from(bgra[off]);
                        g += i32::from(bgra[off + 1]);
                        r += i32::from(bgra[off + 2]);
                    }
                    r >>= 2;
                    g >>= 2;
                    b >>= 2;
                    nv12[y_len + (y / 2) * dst_w + x] =
                        (((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128).clamp(16, 240) as u8;
                    nv12[y_len + (y / 2) * dst_w + x + 1] =
                        (((112 * r - 94 * g - 18 * b + 128) >> 8) + 128).clamp(16, 240) as u8;
                }
            }
        }

        for &(sw, sh, dw, dh) in &[(16usize, 12usize, 16usize, 12usize), (15, 11, 14, 10), (7, 5, 10, 8)]
        {
            let mut bgra = vec![0u8; sw * sh * 4];
            let mut rng = 0xCAFE_BABEu32 ^ (sw as u32);
            for b in &mut bgra {
                rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *b = (rng >> 24) as u8;
            }
            let mut got = vec![0u8; dw * dh * 3 / 2];
            let mut want = vec![0u8; dw * dh * 3 / 2];
            bgra_to_nv12(&bgra, sw, sh, dw, dh, &mut got);
            ref_nv12(&bgra, sw, sh, dw, dh, &mut want);
            assert_eq!(got, want, "mismatch for {sw}x{sh} -> {dw}x{dh}");
        }
    }

    #[test]
    fn encodes_valid_mp4_file_via_media_foundation() {
        let tmp = std::env::temp_dir().join("nanoshot_test_mf_h264.mp4");
        let _ = std::fs::remove_file(&tmp);
        let mut rec = Mp4Recorder::create(&tmp, 64, 48, 15, AudioSource::None).unwrap();
        let bgra = vec![0x60u8; 64 * 48 * 4];
        for _ in 0..3 {
            rec.push_bgra_frame(&bgra, 64, 48, 66).unwrap();
        }
        assert_eq!(rec.frame_count(), 3);
        rec.finish().unwrap();

        let bytes = std::fs::read(&tmp).unwrap();
        let _ = std::fs::remove_file(&tmp);
        assert!(bytes.len() > 64);
        assert_eq!(&bytes[4..8], b"ftyp");
    }
}
