use hinomo_media::{ArtifactExpectation, MediaTools, NvencCodec};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

struct TestDirectory(PathBuf);

impl TestDirectory {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("hinomo-media-{}-{nonce}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn available(executable: &str) -> bool {
    Command::new(executable)
        .arg("-version")
        .output()
        .is_ok_and(|output| output.status.success())
}

fn roundtrip_available() -> bool {
    for tool in ["ffmpeg", "ffprobe"] {
        if !available(tool) {
            let reason = format!("{tool} -version failed; check PATH for {tool}");
            if std::env::var("HINOMO_STRICT_TESTS")
                .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            {
                panic!("HINOMO_STRICT_TESTS: {reason}");
            }
            eprintln!("SKIP: {reason}");
            return false;
        }
    }
    true
}

fn audio_hash(path: &Path) -> Vec<u8> {
    let output = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args([
            "-map", "0:a:0", "-c:a", "copy", "-f", "hash", "-hash", "sha256", "-",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

#[test]
fn ffv1_checkpoint_and_nvenc_output_preserve_the_audio_packets() {
    if !roundtrip_available() {
        return;
    }
    let dir = TestDirectory::new();
    let source = dir.0.join("source.mkv");
    let checkpoint = dir.0.join("checkpoint.mkv");
    let output = dir.0.join("output.mp4");
    let empty = dir.0.join("empty.mp4");
    let generated = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-nostdin",
            "-n",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x240:rate=24",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=1000:sample_rate=48000",
            "-t",
            "1",
            "-c:v",
            "ffv1",
            "-c:a",
            "aac",
        ])
        .arg(&source)
        .output()
        .unwrap();
    assert!(
        generated.status.success(),
        "{}",
        String::from_utf8_lossy(&generated.stderr)
    );
    let tools = MediaTools::default();
    let source_audio = audio_hash(&source);
    let original = fs::read(&source).unwrap();
    tools
        .checkpoint_command(&source, &checkpoint)
        .unwrap()
        .output()
        .unwrap();
    let expected = |codec: &str| ArtifactExpectation {
        dimensions: Some((320, 240)),
        video_codec: Some(codec.into()),
        allowed_video_codecs: None,
        audio_codecs: Some(vec!["aac".into()]),
        duration_ms: Some((1000, 100)),
    };
    let checkpoint_info = tools
        .verify_artifact(&checkpoint, &expected("ffv1"))
        .unwrap();
    tools
        .final_encode_command(&checkpoint, &output, NvencCodec::Hevc)
        .unwrap()
        .output()
        .unwrap();
    let output_info = tools.verify_artifact(&output, &expected("hevc")).unwrap();
    assert_eq!(checkpoint_info.frame_rate, output_info.frame_rate);
    assert_eq!(audio_hash(&checkpoint), source_audio);
    assert_eq!(audio_hash(&output), source_audio);
    assert_eq!(fs::read(&source).unwrap(), original);
    fs::write(&empty, []).unwrap();
    assert!(tools
        .verify_artifact(&empty, &ArtifactExpectation::default())
        .is_err());
    assert!(tools
        .verify_artifact(&dir.0.join("missing.mp4"), &ArtifactExpectation::default())
        .is_err());
    println!("FFV1 -> HEVC NVENC roundtrip verified; AAC packet SHA-256 preserved");
}

#[test]
fn rgb_checkpoints_return_to_the_colors_of_the_source() {
    if !roundtrip_available() {
        return;
    }
    let dir = TestDirectory::new();
    let tools = MediaTools::default();
    let ffmpeg = |before: &[&str], input: &Path, after: &[&str]| {
        let output = Command::new("ffmpeg")
            .args(["-v", "error", "-nostdin", "-n"])
            .args(before)
            .arg("-i")
            .arg(input)
            .args(after)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stderr}");
        output.stdout
    };
    let raw = |path: &Path, format: &str, filter: &str| {
        let output = ["-vf", filter, "-pix_fmt", format, "-f", "rawvideo", "-"];
        ffmpeg(&[], path, &output)
    };
    let close = |left: &[u8], right: &[u8]| {
        assert_eq!(left.len(), right.len());
        let difference = left.iter().zip(right).map(|(a, b)| a.abs_diff(*b)).max();
        assert!(difference.unwrap() <= 3, "{difference:?}");
    };
    // Size, matrix of the values, declared color space and the expected declaration of the result.
    for (size, matrix, declared, expected) in [
        ("320x240", "bt709", "bt709", "bt709"),
        ("320x240", "bt2020", "bt2020nc", "bt2020nc"),
        ("320x240", "bt601", "unknown", "smpte170m"),
        ("1280x720", "bt601", "smpte170m", "smpte170m"),
        ("1280x720", "bt709", "unknown", "bt709"),
    ] {
        let path = |kind: &str| dir.0.join(format!("{size}-{matrix}-{declared}-{kind}.mkv"));
        let (source, checkpoint, result) = (path("source"), path("rgb"), path("result"));
        // A muted orange: its value is different in every matrix and stays inside all of them.
        let color = format!("color=c=0xC89678:s={size}:r=5:d=0.4,format=gbrp");
        let filter = format!(
            "scale=out_color_matrix={matrix}:out_range=tv,format=yuv420p,\
             setparams=range=tv:colorspace={declared}:color_primaries=bt709:color_trc=smpte170m"
        );
        let lavfi = ["-f", "lavfi"];
        let source_name = source.to_str().unwrap();
        ffmpeg(
            &lavfi,
            Path::new(&color),
            &["-vf", &filter, "-c:v", "ffv1", source_name],
        );
        let info = tools.probe(&source).unwrap();
        assert_eq!(
            info.undeclared_matrix().is_some(),
            expected == "bt709" && declared == "unknown"
        );

        let read = format!("scale=in_color_matrix={matrix}");
        let checkpoint_name = checkpoint.to_str().unwrap();
        let rgb = [
            "-vf",
            &read,
            "-pix_fmt",
            "bgr0",
            "-c:v",
            "ffv1",
            checkpoint_name,
        ];
        ffmpeg(&[], &source, &rgb);
        assert!(tools.probe(&checkpoint).unwrap().is_rgb());

        let write = info.rgb_to_yuv_filter();
        let result_name = result.to_str().unwrap();
        ffmpeg(
            &[],
            &checkpoint,
            &["-vf", &write, "-c:v", "ffv1", result_name],
        );
        let written = tools.probe(&result).unwrap();
        assert_eq!(written.color_space.as_deref(), Some(expected));
        assert_eq!(written.color_primaries.as_deref(), Some("bt709"));
        assert_eq!(written.color_transfer.as_deref(), Some("smpte170m"));
        close(
            &raw(&source, "yuv420p", "null"),
            &raw(&result, "yuv420p", "null"),
        );

        // The preview image shows the same colors for the source and for the checkpoint.
        let image = dir.0.join(format!("{size}-{matrix}-{declared}.png"));
        fs::write(&image, tools.extract_frame_png(&source, 0).unwrap()).unwrap();
        let first = "select=eq(n\\,0)";
        let shown = raw(&image, "rgb24", "null");
        close(&shown, &raw(&checkpoint, "rgb24", first)[..shown.len()]);
    }
}

#[test]
fn probe_frame_extraction_and_clip_range_audio_mux_work_end_to_end() {
    if !roundtrip_available() {
        return;
    }
    let dir = TestDirectory::new();
    let source = dir.0.join("source.mkv");
    let video_only = dir.0.join("processed_bgr0.mkv");
    let final_clip = dir.0.join("final_clip.mp4");
    let generated = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-nostdin",
            "-n",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x240:rate=24",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=880:sample_rate=48000",
            "-t",
            "3",
            "-c:v",
            "ffv1",
            "-c:a",
            "aac",
        ])
        .arg(&source)
        .output()
        .unwrap();
    assert!(generated.status.success());

    let tools = MediaTools::default();
    let info = tools.probe(&source).unwrap();
    assert_eq!((info.width, info.height), (320, 240));
    assert_eq!(info.audio_codecs, vec!["aac"]);

    let png = tools.extract_frame_png(&source, 1000).unwrap();
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert!(png.len() > 256);

    let range = hinomo_core::domain::ClipRange::new(500, 2000).unwrap();
    let processed = Command::new("ffmpeg")
        .args([
            "-v", "error", "-nostdin", "-n", "-ss", "0.500", "-t", "1.500", "-i",
        ])
        .arg(&source)
        .args([
            "-an", "-c:v", "ffv1", "-pix_fmt", "bgr0", "-level", "3", "-g", "1",
        ])
        .arg(&video_only)
        .output()
        .unwrap();
    assert!(processed.status.success());

    tools
        .final_encode_with_audio_command(
            &video_only,
            &source,
            Some(range),
            &final_clip,
            NvencCodec::Hevc,
        )
        .unwrap()
        .output()
        .unwrap();
    let final_info = tools
        .verify_artifact(
            &final_clip,
            &ArtifactExpectation {
                dimensions: Some((320, 240)),
                video_codec: Some("hevc".into()),
                allowed_video_codecs: None,
                audio_codecs: Some(vec!["aac".into()]),
                duration_ms: Some((1500, 250)),
            },
        )
        .unwrap();
    assert_eq!(final_info.video_codec, "hevc");
    assert_eq!(final_info.audio_codecs, vec!["aac"]);
}

#[test]
fn soft_mux_srt_into_mp4_and_mkv_preserves_audio_and_subtitle_streams() {
    if !roundtrip_available() {
        return;
    }
    let dir = TestDirectory::new();
    let source = dir.0.join("source.mkv");
    let video_only = dir.0.join("processed.mkv");
    let srt_path = dir.0.join("subs.srt");
    let mp4_out = dir.0.join("muxed.mp4");
    let mkv_out = dir.0.join("muxed.mkv");
    let wav_out = dir.0.join("stt.wav");

    let generated = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-nostdin",
            "-n",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x240:rate=24",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000",
            "-t",
            "2",
            "-c:v",
            "ffv1",
            "-c:a",
            "aac",
        ])
        .arg(&source)
        .output()
        .unwrap();
    assert!(generated.status.success());

    let processed = Command::new("ffmpeg")
        .args(["-v", "error", "-nostdin", "-n", "-i"])
        .arg(&source)
        .args([
            "-an", "-c:v", "ffv1", "-pix_fmt", "bgr0", "-level", "3", "-g", "1",
        ])
        .arg(&video_only)
        .output()
        .unwrap();
    assert!(processed.status.success());

    fs::write(
        &srt_path,
        "1\n00:00:00,000 --> 00:00:00,900\n안녕하세요\n\n2\n00:00:01,000 --> 00:00:01,900\n테스트 자막\n\n",
    )
    .unwrap();

    let tools = MediaTools::default();
    tools
        .extract_audio_for_stt_command(
            &source,
            Some(hinomo_core::domain::ClipRange::new(250, 1750).unwrap()),
            &wav_out,
        )
        .unwrap()
        .output()
        .unwrap();
    let wav_probe = Command::new("ffprobe")
        .args(["-v", "error", "-show_streams", "-of", "json"])
        .arg(&wav_out)
        .output()
        .unwrap();
    assert!(wav_probe.status.success());
    let wav_json: serde_json::Value = serde_json::from_slice(&wav_probe.stdout).unwrap();
    assert_eq!(wav_json["streams"][0]["sample_rate"], "16000");
    assert_eq!(wav_json["streams"][0]["channels"], 1);
    assert_eq!(wav_json["streams"][0]["codec_name"], "pcm_s16le");

    tools
        .final_encode_with_audio_and_subtitles_command(
            &video_only,
            &source,
            None,
            Some(&srt_path),
            Some("ko"),
            &mp4_out,
            NvencCodec::Hevc,
        )
        .unwrap()
        .output()
        .unwrap();
    let mp4_info = tools.probe(&mp4_out).unwrap();
    assert_eq!(mp4_info.video_codec, "hevc");
    assert_eq!(mp4_info.audio_codecs, vec!["aac"]);
    assert_eq!(mp4_info.subtitle_codecs, vec!["mov_text"]);

    tools
        .final_encode_with_audio_and_subtitles_command(
            &video_only,
            &source,
            None,
            Some(&srt_path),
            Some("ko"),
            &mkv_out,
            NvencCodec::Hevc,
        )
        .unwrap()
        .output()
        .unwrap();
    let mkv_info = tools.probe(&mkv_out).unwrap();
    assert_eq!(mkv_info.video_codec, "hevc");
    assert_eq!(mkv_info.audio_codecs, vec!["aac"]);
    assert_eq!(mkv_info.subtitle_codecs, vec!["subrip"]);
}
