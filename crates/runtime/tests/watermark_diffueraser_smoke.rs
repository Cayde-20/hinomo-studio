use async_trait::async_trait;
use hinomo_core::{
    domain::{ClipRange, PrivateMode, SourceMedia},
    ipc::{EngineErrorCode, EventBody, RunSpec},
};
use hinomo_runtime::supervisor::{
    ArtifactValidation, AttemptDisposition, AttemptRequest, EngineCommand, GpuMonitor,
    RecoveryError, Supervisor, SupervisorConfig,
};
use serde_json::{json, Map, Value};
use std::{
    fs,
    num::NonZeroU32,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::Duration,
};
use tokio::{sync::broadcast, time};
use tokio_util::sync::CancellationToken;

struct ReadyGpu;
#[async_trait]
impl GpuMonitor for ReadyGpu {
    async fn available_vram_mb(&self) -> Result<u64, RecoveryError> {
        Ok(16384)
    }
}

fn supervisor() -> Supervisor {
    Supervisor::new(
        Arc::new(ReadyGpu),
        SupervisorConfig {
            cancel_grace: Duration::from_secs(5),
            io_timeout: Duration::from_secs(10),
            recovery_timeout: Duration::from_millis(180),
            recovery_interval: Duration::from_millis(20),
            attempt_timeout: Some(Duration::from_secs(120)),
            stderr_capacity: 16 * 1024,
        },
    )
}

fn python() -> PathBuf {
    std::env::var_os("HINOMO_PYTHON")
        .map(PathBuf::from)
        .unwrap_or_else(|| "python".into())
}

fn repository_path(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative)
        .canonicalize()
        .unwrap()
}

fn engine_command() -> EngineCommand {
    EngineCommand {
        env: Default::default(),
        program: python(),
        args: vec![repository_path("engines/watermark-diffueraser/entrypoint.py").into_os_string()],
    }
}

fn run_tool(arguments: &[&str]) -> std::process::Output {
    Command::new(python())
        .arg(repository_path("tests/fixtures/lama_video_tool.py"))
        .args(arguments)
        .output()
        .unwrap()
}

fn video_dependencies_available() -> bool {
    let available = Command::new(python())
        .args(["-c", "import av, cv2, numpy"])
        .output()
        .is_ok_and(|output| output.status.success());
    if !available {
        eprintln!("SKIP: set HINOMO_PYTHON to an interpreter with av, opencv and numpy");
    }
    available
}

fn make_source(directory: &Path, frames: u32) -> PathBuf {
    let source = directory.join("source.mkv");
    let output = run_tool(&["make", source.to_str().unwrap(), &frames.to_string()]);
    assert!(output.status.success(), "{output:?}");
    source
}

fn request(
    work_root: &Path,
    source: &Path,
    output_name: &str,
    clip_range: Option<ClipRange>,
    params: Value,
) -> AttemptRequest {
    AttemptRequest {
        command: engine_command(),
        job_id: "diffueraser-job".into(),
        stage_id: "watermark-removal".into(),
        spec: RunSpec {
            engine_id: "watermark-diffueraser".into(),
            attempt: NonZeroU32::MIN,
            source_media: SourceMedia::new(source).unwrap(),
            output_path: output_name.into(),
            clip_range,
            private_mode: PrivateMode(false),
            params: params.as_object().unwrap().clone(),
        },
        work_root: work_root.into(),
        required_vram_mb: 12288,
        validation: ArtifactValidation::NonEmptyFile,
    }
}

fn dry_run_params(chunk_frames: u32) -> Value {
    json!({
        "mask_regions": [[0.2, 0.2, 0.3, 0.25]],
        "crop_padding": 32,
        "chunk_frames": chunk_frames,
        "max_img_size": 960,
        "num_inference_steps": 2,
        "dry_run_inpaint": true
    })
}

fn contains_file(root: &Path, name: &str) -> bool {
    fs::read_dir(root).unwrap().any(|entry| {
        let path = entry.unwrap().path();
        path.file_name().is_some_and(|value| value == name)
            || (path.is_dir() && contains_file(&path, name))
    })
}

fn verify_output(source: &Path, output: &Path, expected_codec: &str, expected_frames: u32) {
    let script = r#"
import av, numpy, sys
src_path, out_path, codec, frames = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4])
with av.open(src_path) as s:
    sv = s.streams.video[0]
    src_dims = (sv.codec_context.width, sv.codec_context.height)
    src_frame = next(s.decode(sv)).to_ndarray(format="rgb24")
with av.open(out_path) as o:
    ov = o.streams.video[0]
    assert ov.codec_context.name == codec, ov.codec_context.name
    assert (ov.codec_context.width, ov.codec_context.height) == src_dims
    out_frames = [f.to_ndarray(format="rgb24") for f in o.decode(ov)]
assert len(out_frames) == frames, (len(out_frames), frames)
h, w = src_frame.shape[:2]
diff = numpy.abs(
    src_frame[int(h*0.2):int(h*0.45), int(w*0.2):int(w*0.5)].astype(int)
    - out_frames[0][int(h*0.2):int(h*0.45), int(w*0.2):int(w*0.5)].astype(int)
).mean()
assert diff > 0.1, f"expected ROI to be modified (mean delta {diff})"
"#;
    let check = Command::new(python())
        .args([
            "-c",
            script,
            source.to_str().unwrap(),
            output.to_str().unwrap(),
            expected_codec,
            &expected_frames.to_string(),
        ])
        .output()
        .unwrap();
    assert!(
        check.status.success(),
        "verification failed: {}",
        String::from_utf8_lossy(&check.stderr)
    );
}

#[tokio::test]
async fn invalid_payloads_are_rejected_with_invalid_input() {
    let root = tempfile::tempdir().unwrap();
    let file_source = root.path().join("not-a-video.mkv");
    fs::write(&file_source, b"not a video").unwrap();
    let cases: Vec<(&str, PathBuf, Value)> = vec![
        (
            "out.mkv",
            file_source.clone(),
            json!({"mask_regions": [], "dry_run_inpaint": true}),
        ),
        (
            "out.mkv",
            file_source.clone(),
            json!({"mask_regions": [[0.8, 0.1, 0.3, 0.2]], "dry_run_inpaint": true}),
        ),
        (
            "out.mkv",
            file_source.clone(),
            json!({"mask_regions": [[0.1, 0.8, 0.2, 0.3]], "dry_run_inpaint": true}),
        ),
        (
            "out.mkv",
            file_source.clone(),
            json!({"mask_regions": [[0.1, 0.1, 0.2, 0.2]], "chunk_frames": 0}),
        ),
        (
            "out.mkv",
            file_source.clone(),
            json!({"mask_regions": [[0.1, 0.1, 0.2, 0.2]], "chunk_frames": 65}),
        ),
        (
            "out.mkv",
            file_source.clone(),
            json!({"mask_regions": [[0.1, 0.1, 0.2, 0.2]], "num_inference_steps": 0}),
        ),
        (
            "out.mkv",
            file_source.clone(),
            json!({"mask_regions": [[0.1, 0.1, 0.2, 0.2]], "num_inference_steps": 51}),
        ),
        (
            "out.mkv",
            file_source.clone(),
            json!({"mask_regions": [[0.1, 0.1, 0.2, 0.2]], "max_img_size": 128}),
        ),
        (
            "out.mkv",
            file_source.clone(),
            json!({"mask_regions": [[0.1, 0.1, 0.2, 0.2]], "crop_padding": -1}),
        ),
        (
            "out.mkv",
            file_source.clone(),
            json!({"mask_regions": [[0.1, 0.1, 0.2, 0.2]], "device": "tpu"}),
        ),
        (
            "out.mkv",
            file_source.clone(),
            json!({"mask_regions": [[0.1, 0.1, 0.2, 0.2]], "dry_run_inpaint": "yes"}),
        ),
        ("out.avi", file_source.clone(), dry_run_params(8)),
        ("out.mkv", root.path().to_path_buf(), dry_run_params(8)),
    ];
    for (output, source, params) in cases {
        let report = supervisor()
            .execute(
                request(root.path(), &source, output, None, params.clone()),
                CancellationToken::new(),
            )
            .await
            .unwrap();
        assert!(
            matches!(
                &report.disposition,
                AttemptDisposition::Failed {
                    code: EngineErrorCode::InvalidInput,
                    ..
                }
            ),
            "{params}: {:?}",
            report.disposition
        );
    }
}

#[tokio::test]
async fn dry_run_inpaint_writes_ffv1_and_mp4_with_chunk_progress() {
    if !video_dependencies_available() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let source = make_source(root.path(), 20);
    for (name, codec) in [("out.mkv", "ffv1"), ("out.mp4", "h264")] {
        let report = supervisor()
            .execute(
                request(root.path(), &source, name, None, dry_run_params(6)),
                CancellationToken::new(),
            )
            .await
            .unwrap();
        let AttemptDisposition::Completed(artifact) = &report.disposition else {
            panic!(
                "{name}: {:?}\n{}",
                report.disposition,
                String::from_utf8_lossy(&report.stderr_tail)
            );
        };
        let progress: Vec<(u64, u64, Option<String>)> = report
            .events
            .iter()
            .filter_map(|event| match &event.body {
                EventBody::Progress { report } => Some((
                    report.completed(),
                    report.total().get(),
                    report.message().map(str::to_owned),
                )),
                _ => None,
            })
            .collect();
        assert_eq!(progress.last().map(|p| (p.0, p.1)), Some((20, 20)));
        assert!(progress.windows(2).all(|pair| pair[0].0 <= pair[1].0));
        assert!(progress
            .iter()
            .any(|p| p.2.as_deref().is_some_and(|m| m.contains("inpaint chunk"))));
        verify_output(&source, artifact.path(), codec, 20);
    }
}

#[tokio::test]
async fn dry_run_inpaint_honours_clip_range() {
    if !video_dependencies_available() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let source = make_source(root.path(), 24);
    let clip = Some(ClipRange::new(250, 750).unwrap());
    let report = supervisor()
        .execute(
            request(root.path(), &source, "clip.mkv", clip, dry_run_params(4)),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    let AttemptDisposition::Completed(artifact) = &report.disposition else {
        panic!("{:?}", report.disposition);
    };
    let counted = run_tool(&["count", artifact.path().to_str().unwrap()]);
    assert_eq!(String::from_utf8_lossy(&counted.stdout).trim(), "12");
}

#[tokio::test]
async fn cancel_stops_chunk_loop_and_removes_partial_output() {
    if !video_dependencies_available() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let source = make_source(root.path(), 1500);
    let (events, mut receiver) = broadcast::channel(256);
    let cancel = CancellationToken::new();
    let token = cancel.clone();
    let attempt = request(
        root.path(),
        &source,
        "cancelled.mkv",
        None,
        dry_run_params(4),
    );
    let worker = tokio::spawn(async move {
        supervisor()
            .execute_with_events(attempt, token, Some(events))
            .await
    });
    time::timeout(Duration::from_secs(60), async {
        loop {
            let event = receiver.recv().await.unwrap();
            if let EventBody::Progress { report } = event.body {
                if report.completed() > 0 {
                    break;
                }
            }
        }
    })
    .await
    .unwrap();
    cancel.cancel();
    let report = time::timeout(Duration::from_secs(60), worker)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(report.disposition, AttemptDisposition::Cancelled);
    assert!(report.tree_terminated);
    assert!(report
        .events
        .iter()
        .any(|event| matches!(event.body, EventBody::Cancelled)));
    assert!(!contains_file(root.path(), "cancelled.mkv"));
}

#[tokio::test]
async fn non_dry_run_reports_model_missing_or_unsupported() {
    if !video_dependencies_available() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let source = make_source(root.path(), 4);
    let missing_dir = root.path().join("no-such-diffueraser-weights");
    let report = supervisor()
        .execute(
            request(
                root.path(),
                &source,
                "out.mkv",
                None,
                json!({
                    "mask_regions": [[0.2, 0.2, 0.2, 0.2]],
                    "model_path": missing_dir.to_str().unwrap(),
                    "dry_run_inpaint": false
                }),
            ),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert!(
        matches!(
            &report.disposition,
            AttemptDisposition::Failed {
                code: EngineErrorCode::ModelMissing | EngineErrorCode::Unsupported,
                ..
            }
        ),
        "{:?}",
        report.disposition
    );
}

#[test]
fn catalog_defaults_match_diffueraser_engine() {
    let catalog = hinomo_runtime::catalog::EngineCatalog::builtin().unwrap();
    let entry = catalog.get("watermark-diffueraser").unwrap();
    assert_eq!(
        entry.entrypoint.as_deref(),
        Some("engines/watermark-diffueraser/entrypoint.py")
    );
    let defaults: Map<String, Value> = entry
        .default_params
        .iter()
        .map(|(k, v)| (k.clone(), serde_json::to_value(v).unwrap()))
        .collect();
    assert_eq!(defaults["crop_padding"], 64);
    assert_eq!(defaults["chunk_frames"], 16);
    assert_eq!(defaults["max_img_size"], 960);
    assert_eq!(defaults["num_inference_steps"], 2);
    assert_eq!(defaults["dry_run_inpaint"], false);
}
