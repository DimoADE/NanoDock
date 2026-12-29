//! Integration tests for Module 4 (`QL-P2-01` & `QL-P2-04`): process-isolated GPU Video/Audio
//! preview host and process-isolated Windows Shell thumbnail extension host.

use std::fs;
use std::io::{self, Cursor};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_OFFLINE, FILE_FLAGS_AND_ATTRIBUTES, SetFileAttributesW,
};
use windows::core::PCWSTR;

use shell_files::model::path_ext::encode_wide_extended_path;
use shell_files::win_shell::{
    DecodedVideoFrame, ExtractedShellThumbnail, FILES_THUMB_HOST_FLAG, FILES_VIDEO_HOST_FLAG,
    IsolatedThumbHostClient, IsolatedVideoHostClient, MAX_VIDEO_FRAME_EDGE, ThumbHostConfig,
    ThumbHostRequest, ThumbHostResponse, VideoHostConfig, VideoHostRequest, VideoHostResponse,
    bgra_dib_to_straight_rgba, bgra_stride_to_rgba, decode_thumb_host_request,
    decode_thumb_host_response, decode_video_host_request, decode_video_host_response,
    dispatch_files_thumb_host_cli, dispatch_files_video_host_cli, downscale_rgba_bilinear,
    encode_thumb_host_request, encode_thumb_host_response, encode_video_host_request,
    encode_video_host_response, is_online_only_path, is_shell_thumbnail_fallback_extension,
    run_thumb_host_loop, run_video_host_loop,
};

static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(label: &str) -> Self {
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "nanofiles-ql-hosts-{label}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp test dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct OfflineAttrGuard(PathBuf);

impl OfflineAttrGuard {
    fn mark_offline(path: &Path) -> Self {
        let wide = encode_wide_extended_path(path);
        // SAFETY: `wide` is NUL-terminated UTF-16 path to a temporary test file we created.
        unsafe {
            SetFileAttributesW(PCWSTR(wide.as_ptr()), FILE_ATTRIBUTE_OFFLINE)
                .expect("set FILE_ATTRIBUTE_OFFLINE on test file");
        }
        Self(path.to_path_buf())
    }
}

impl Drop for OfflineAttrGuard {
    fn drop(&mut self) {
        let wide = encode_wide_extended_path(&self.0);
        // SAFETY: Restores normal attributes before temp dir cleanup.
        unsafe {
            let _ = SetFileAttributesW(
                PCWSTR(wide.as_ptr()),
                FILE_FLAGS_AND_ATTRIBUTES(FILE_ATTRIBUTE_NORMAL.0),
            );
        }
    }
}

#[test]
fn video_host_codec_and_in_memory_stdio_loop_round_trip() {
    let requests = [
        VideoHostRequest::Ping,
        VideoHostRequest::Probe { path: PathBuf::from(r"C:\Media\clip.mp4"), max_poster_edge: 512 },
        VideoHostRequest::DecodeFrameAt {
            path: PathBuf::from(r"C:\Media\clip.mp4"), position_ms: 2_500, max_edge: 960,
        },
        VideoHostRequest::Shutdown,
    ];
    for req in &requests {
        let encoded = encode_video_host_request(req).expect("encode video request");
        assert!(encoded.ends_with('\n'));
        assert_eq!(&decode_video_host_request(&encoded).expect("decode video request"), req);
    }

    let sample_rgba = BASE64_STANDARD.encode([255u8, 0, 0, 255]);
    let responses = [
        VideoHostResponse::Pong,
        VideoHostResponse::MediaInfo {
            duration_ms: Some(12_345), width: 1920, height: 1080, is_video: true, has_audio: true,
            poster_width: 1, poster_height: 1, poster_rgba_b64: sample_rgba.clone(),
        },
        VideoHostResponse::Frame {
            position_ms: 2_500, duration_ms: Some(12_345), width: 1, height: 1, rgba_b64: sample_rgba,
        },
        VideoHostResponse::Error("corrupted codec".to_owned()),
    ];
    for resp in &responses {
        let encoded = encode_video_host_response(resp).expect("encode video response");
        assert!(encoded.ends_with('\n') && encoded.contains("\"status\""));
        assert_eq!(&decode_video_host_response(&encoded).expect("decode video response"), resp);
    }

    assert!(decode_video_host_request("not-json").is_err());
    assert!(decode_video_host_response("{invalid").is_err());
    assert!(dispatch_files_video_host_cli(&["app.exe".to_owned()]).is_none());
    assert_eq!(FILES_VIDEO_HOST_FLAG, "--files-video-host");

    let temp = TempDirGuard::new("video-loop");
    let mut input = String::new();
    input.push_str(&encode_video_host_request(&VideoHostRequest::Ping).unwrap());
    input.push_str("corrupted-json\n");
    input.push_str(
        &encode_video_host_request(&VideoHostRequest::Probe {
            path: temp.path().join("missing.mp4"), max_poster_edge: 256,
        })
        .unwrap(),
    );
    input.push_str(&encode_video_host_request(&VideoHostRequest::Shutdown).unwrap());

    let mut output = Vec::new();
    run_video_host_loop(Cursor::new(input.as_bytes()), &mut output).expect("run video host loop");
    let text = String::from_utf8(output).expect("utf8 lines");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 4);
    assert_eq!(decode_video_host_response(lines[0]).unwrap(), VideoHostResponse::Pong);
    assert!(matches!(decode_video_host_response(lines[1]).unwrap(), VideoHostResponse::Error(_)));
    assert!(matches!(decode_video_host_response(lines[2]).unwrap(), VideoHostResponse::Error(_)));
    assert_eq!(decode_video_host_response(lines[3]).unwrap(), VideoHostResponse::Pong);
}

#[test]
fn video_host_bgra_swizzle_and_bilinear_downscale() {
    let src = vec![
        255, 0, 0, 0, 0, 255, 0, 0, 99, 99, 99, 99,
        0, 0, 255, 0, 255, 255, 255, 0, 88, 88, 88, 88,
    ];
    let top_down = bgra_stride_to_rgba(&src, 2, 2, 12).expect("top-down swizzle");
    assert_eq!(top_down, vec![0, 0, 255, 255, 0, 255, 0, 255, 255, 0, 0, 255, 255, 255, 255, 255]);

    let bottom_up = bgra_stride_to_rgba(&src, 2, 2, -12).expect("bottom-up swizzle");
    assert_eq!(bottom_up, vec![255, 0, 0, 255, 255, 255, 255, 255, 0, 0, 255, 255, 0, 255, 0, 255]);
    assert!(bgra_stride_to_rgba(&[0u8; 4], 2, 2, 8).is_err());

    let mut orange = Vec::with_capacity(4 * 2 * 4);
    for _ in 0..8 {
        orange.extend_from_slice(&[240, 120, 30, 255]);
    }
    let (dw, dh, scaled) = downscale_rgba_bilinear(&orange, 4, 2, 2);
    assert_eq!((dw, dh), (2, 1));
    assert_eq!(scaled, vec![240, 120, 30, 255, 240, 120, 30, 255]);

    let (uw, uh, same) = downscale_rgba_bilinear(&orange, 4, 2, MAX_VIDEO_FRAME_EDGE + 500);
    assert_eq!((uw, uh), (4, 2));
    assert_eq!(same, orange);
}

#[test]
fn video_host_timeout_job_object_kill_and_circuit_breaker() {
    let in_proc = IsolatedVideoHostClient::default();
    in_proc.ping().expect("in-process video host ping");
    assert!(!in_proc.circuit_state().is_open);

    let temp = TempDirGuard::new("video-hang");
    let hang_script = temp.path().join("hang_video_host.cmd");
    fs::write(&hang_script, "@echo off\r\nping -n 30 127.0.0.1 >nul\r\n").expect("write hang cmd");

    let client = IsolatedVideoHostClient::new(VideoHostConfig {
        host_exe: Some(hang_script),
        request_timeout: Duration::from_millis(220),
        max_consecutive_failures: 2,
        circuit_cooldown: Duration::from_secs(30),
    });

    let err = client.ping().expect_err("hanging video child must time out");
    assert_eq!(err.kind(), io::ErrorKind::TimedOut);

    let state = client.circuit_state();
    assert!(state.is_open, "video host circuit should open after 2 consecutive timeouts");
    assert_eq!(state.timeout_count, 2);
    assert!(state.spawn_count >= 2);

    let dummy_video = temp.path().join("demo.mp4");
    fs::write(&dummy_video, b"not-a-video").expect("write dummy video");
    assert_eq!(client.probe_media(&dummy_video, 320).unwrap_err().kind(), io::ErrorKind::TimedOut);
    assert_eq!(client.decode_frame_at(&dummy_video, 500, 320).unwrap_err().kind(), io::ErrorKind::TimedOut);
    assert_eq!(client.circuit_state().spawn_count, state.spawn_count);

    client.reset_circuit();
    assert!(!client.circuit_state().is_open);
    assert_eq!(client.circuit_state().consecutive_failures, 0);
}

#[test]
fn thumb_host_codec_and_in_memory_stdio_loop_round_trip() {
    let requests = [
        ThumbHostRequest::Ping,
        ThumbHostRequest::ExtractThumbnail { path: PathBuf::from(r"C:\Design\hero.psd"), target_px: 256 },
        ThumbHostRequest::Shutdown,
    ];
    for req in &requests {
        let encoded = encode_thumb_host_request(req).expect("encode thumb request");
        assert!(encoded.ends_with('\n'));
        assert_eq!(&decode_thumb_host_request(&encoded).expect("decode thumb request"), req);
    }

    let sample_b64 = BASE64_STANDARD.encode([10u8, 20, 30, 255]);
    let responses = [
        ThumbHostResponse::Pong,
        ThumbHostResponse::Thumbnail { width: 1, height: 1, rgba_b64: sample_b64 },
        ThumbHostResponse::Unavailable,
        ThumbHostResponse::Error("handler failed".to_owned()),
    ];
    for resp in &responses {
        let encoded = encode_thumb_host_response(resp).expect("encode thumb response");
        assert!(encoded.ends_with('\n') && encoded.contains("\"status\""));
        assert_eq!(&decode_thumb_host_response(&encoded).expect("decode thumb response"), resp);
    }

    assert!(decode_thumb_host_request("bad-json").is_err());
    assert!(decode_thumb_host_response("{bad").is_err());
    assert!(dispatch_files_thumb_host_cli(&["app.exe".to_owned()]).is_none());
    assert_eq!(FILES_THUMB_HOST_FLAG, "--files-thumb-host");

    let temp = TempDirGuard::new("thumb-loop");
    let mut input = String::new();
    input.push_str(&encode_thumb_host_request(&ThumbHostRequest::Ping).unwrap());
    input.push_str("broken-frame\n");
    input.push_str(
        &encode_thumb_host_request(&ThumbHostRequest::ExtractThumbnail {
            path: temp.path().join("missing.psd"), target_px: 128,
        })
        .unwrap(),
    );
    input.push_str(&encode_thumb_host_request(&ThumbHostRequest::Shutdown).unwrap());

    let mut output = Vec::new();
    run_thumb_host_loop(Cursor::new(input.as_bytes()), &mut output).expect("run thumb host loop");
    let text = String::from_utf8(output).expect("utf8 lines");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 4);
    assert_eq!(decode_thumb_host_response(lines[0]).unwrap(), ThumbHostResponse::Pong);
    assert!(matches!(decode_thumb_host_response(lines[1]).unwrap(), ThumbHostResponse::Error(_)));
    assert_eq!(decode_thumb_host_response(lines[2]).unwrap(), ThumbHostResponse::Unavailable);
    assert_eq!(decode_thumb_host_response(lines[3]).unwrap(), ThumbHostResponse::Pong);
}

#[test]
fn thumb_host_extension_matrix_and_dib_conversion() {
    let supported = [
        "mp4", "mkv", "mov", "avi", "wmv", "webm", "m4v", "flv", "ts", "psd", "ai", "eps", "pdf",
        "svg", "heic", "heif", "avif", "raw", "cr2", "cr3", "nef", "arw", "dng", "blend", "epub",
        "stl", "obj", "fbx", "indd", "docx", "xlsx", "pptx",
    ];
    for ext in supported {
        assert!(is_shell_thumbnail_fallback_extension(Path::new(&format!(r"C:\Assets\sample.{ext}"))));
        assert!(is_shell_thumbnail_fallback_extension(Path::new(&format!(
            r"C:\Assets\SAMPLE.{}",
            ext.to_ascii_uppercase()
        ))));
    }
    for unsupported in ["sample.txt", "main.rs", "data.json", "README", r"C:\folder.mp4\README", "photo.jpg"] {
        assert!(!is_shell_thumbnail_fallback_extension(Path::new(unsupported)));
    }

    let opaque_bgra = [0x11u8, 0x22, 0x33, 0x00, 0xAA, 0xBB, 0xCC, 0x00];
    assert_eq!(
        bgra_dib_to_straight_rgba(&opaque_bgra, 24),
        vec![0x33, 0x22, 0x11, 255, 0xCC, 0xBB, 0xAA, 255]
    );

    let premul_bgra = [0u8, 64, 128, 128, 0, 0, 0, 0];
    let straight = bgra_dib_to_straight_rgba(&premul_bgra, 32);
    assert_eq!(straight[0], 255);
    assert!((127..=128).contains(&straight[1]));
    assert_eq!(straight[2], 0);
    assert_eq!(straight[3], 128);
    assert_eq!(&straight[4..8], &[0, 0, 0, 0]);
}

#[test]
fn thumb_host_timeout_job_object_kill_and_graceful_degradation() {
    let in_proc = IsolatedThumbHostClient::default();
    in_proc.ping().expect("in-process thumb host ping");
    assert!(!in_proc.circuit_state().is_open);

    let temp = TempDirGuard::new("thumb-hang");
    let hang_script = temp.path().join("hang_thumb_host.cmd");
    fs::write(&hang_script, "@echo off\r\nping -n 30 127.0.0.1 >nul\r\n").expect("write hang cmd");

    let client = IsolatedThumbHostClient::new(ThumbHostConfig {
        host_exe: Some(hang_script),
        request_timeout: Duration::from_millis(200),
        max_consecutive_failures: 3,
        circuit_cooldown: Duration::from_secs(30),
    });

    let sample = temp.path().join("design.psd");
    fs::write(&sample, b"fake-psd").expect("write fake psd");
    assert!(client.extract_thumbnail(&sample, 256).expect("timeout degrades to Ok(None)").is_none());

    assert_eq!(client.ping().expect_err("hanging thumb host must time out").kind(), io::ErrorKind::TimedOut);
    let state = client.circuit_state();
    assert!(state.is_open && state.timeout_count >= 3);

    let spawns_when_open = state.spawn_count;
    assert!(client.extract_thumbnail(&sample, 256).expect("open circuit degrades to Ok(None)").is_none());
    assert_eq!(client.circuit_state().spawn_count, spawns_when_open);

    client.reset_circuit();
    assert!(!client.circuit_state().is_open);
    assert_eq!(client.circuit_state().consecutive_failures, 0);
}

#[test]
fn online_only_cloud_anti_hydration_guard_blocks_both_hosts() {
    let temp = TempDirGuard::new("cloud-guard");
    let cloud_video = temp.path().join("cloud_movie.mp4");
    fs::write(&cloud_video, b"placeholder").expect("write placeholder file");
    let _offline_guard = OfflineAttrGuard::mark_offline(&cloud_video);

    assert!(is_online_only_path(&cloud_video));

    let thumb_client = IsolatedThumbHostClient::default();
    assert!(thumb_client.extract_thumbnail(&cloud_video, 256).unwrap().is_none());

    let req = encode_thumb_host_request(&ThumbHostRequest::ExtractThumbnail {
        path: cloud_video.clone(), target_px: 256,
    })
    .unwrap();
    let mut out = Vec::new();
    run_thumb_host_loop(Cursor::new(req.as_bytes()), &mut out).expect("thumb loop");
    assert_eq!(
        decode_thumb_host_response(std::str::from_utf8(&out).unwrap()).unwrap(),
        ThumbHostResponse::Unavailable
    );

    let video_client = IsolatedVideoHostClient::default();
    assert_eq!(video_client.probe_media(&cloud_video, 256).unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(video_client.decode_frame_at(&cloud_video, 0, 256).unwrap_err().kind(), io::ErrorKind::PermissionDenied);

    let vreq = encode_video_host_request(&VideoHostRequest::Probe {
        path: cloud_video, max_poster_edge: 256,
    })
    .unwrap();
    let mut vout = Vec::new();
    run_video_host_loop(Cursor::new(vreq.as_bytes()), &mut vout).expect("video loop");
    let vresp = decode_video_host_response(std::str::from_utf8(&vout).unwrap()).unwrap();
    assert!(matches!(vresp, VideoHostResponse::Error(ref msg) if msg.contains("online-only")));
}

#[test]
fn mock_child_stdio_ipc_round_trips_decoded_frames_and_thumbnails() {
    let temp = TempDirGuard::new("mock-ipc");
    let media_file = temp.path().join("sample.mp4");
    fs::write(&media_file, b"0123456789").expect("write dummy media");

    let one_px_rgba = vec![12u8, 34, 56, 255];
    let one_px_b64 = BASE64_STANDARD.encode(&one_px_rgba);

    let video_resp = encode_video_host_response(&VideoHostResponse::MediaInfo {
        duration_ms: Some(9_000), width: 1280, height: 720, is_video: true, has_audio: true,
        poster_width: 1, poster_height: 1, poster_rgba_b64: one_px_b64.clone(),
    })
    .unwrap();
    let frame_resp = encode_video_host_response(&VideoHostResponse::Frame {
        position_ms: 1_500, duration_ms: Some(9_000), width: 1, height: 1, rgba_b64: one_px_b64.clone(),
    })
    .unwrap();
    let video_resp_path = temp.path().join("video_resp.jsonl");
    fs::write(&video_resp_path, format!("{video_resp}{frame_resp}")).unwrap();

    let mock_video_cmd = temp.path().join("mock_video_host.cmd");
    fs::write(&mock_video_cmd, format!("@echo off\r\ntype \"{}\"\r\n", video_resp_path.display())).unwrap();

    let vclient = IsolatedVideoHostClient::new(VideoHostConfig {
        host_exe: Some(mock_video_cmd),
        request_timeout: Duration::from_secs(2),
        max_consecutive_failures: 2,
        circuit_cooldown: Duration::from_secs(10),
    });
    let meta = vclient.probe_media(&media_file, 256).expect("probe via mock child");
    assert_eq!(meta.duration_ms, Some(9_000));
    assert_eq!((meta.width, meta.height), (1280, 720));
    assert!(meta.is_video && meta.has_audio);
    assert_eq!(meta.size_bytes, 10);
    assert_eq!(meta.extension, "mp4");
    assert_eq!(meta.poster_rgba, one_px_rgba);

    let frame: DecodedVideoFrame = vclient.decode_frame_at(&media_file, 1_500, 256).expect("decode frame");
    assert_eq!(frame.position_ms, 1_500);
    assert_eq!((frame.width, frame.height), (1, 1));
    assert_eq!(frame.rgba, one_px_rgba);

    let thumb_resp = encode_thumb_host_response(&ThumbHostResponse::Thumbnail {
        width: 1, height: 1, rgba_b64: one_px_b64,
    })
    .unwrap();
    let thumb_resp_path = temp.path().join("thumb_resp.jsonl");
    fs::write(&thumb_resp_path, thumb_resp).unwrap();

    let mock_thumb_cmd = temp.path().join("mock_thumb_host.cmd");
    fs::write(&mock_thumb_cmd, format!("@echo off\r\ntype \"{}\"\r\n", thumb_resp_path.display())).unwrap();

    let tclient = IsolatedThumbHostClient::new(ThumbHostConfig {
        host_exe: Some(mock_thumb_cmd),
        request_timeout: Duration::from_secs(2),
        max_consecutive_failures: 3,
        circuit_cooldown: Duration::from_secs(10),
    });
    let thumb: ExtractedShellThumbnail = tclient
        .extract_thumbnail(&media_file, 256)
        .expect("extract thumb via mock child")
        .expect("expected decoded thumbnail");
    assert_eq!((thumb.width, thumb.height), (1, 1));
    assert_eq!(thumb.rgba, one_px_rgba);
}
