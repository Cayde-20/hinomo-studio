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
