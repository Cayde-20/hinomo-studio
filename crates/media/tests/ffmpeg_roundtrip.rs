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
    if !available("ffmpeg") || !available("ffprobe") {
        eprintln!("SKIP: ffmpeg and ffprobe are required for the hardware roundtrip");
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
fn probe_frame_extraction_and_clip_range_audio_mux_work_end_to_end() {
    if !available("ffmpeg") || !available("ffprobe") {
        eprintln!("SKIP: ffmpeg and ffprobe are required for the hardware roundtrip");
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
                audio_codecs: Some(vec!["aac".into()]),
                duration_ms: Some((1500, 250)),
            },
        )
        .unwrap();
    assert_eq!(final_info.video_codec, "hevc");
    assert_eq!(final_info.audio_codecs, vec!["aac"]);
}
