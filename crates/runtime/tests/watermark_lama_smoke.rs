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

const REGION: [f64; 4] = [0.625, 0.75, 0.25, 0.125];
const PADDING: u32 = 16;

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
        args: vec![repository_path("engines/watermark-lama/entrypoint.py").into_os_string()],
    }
}

fn run_tool(arguments: &[&str]) -> std::process::Output {
    Command::new(python())
        .arg(repository_path("tests/fixtures/lama_video_tool.py"))
        .args(arguments)
        .output()
        .unwrap()
}

/// The dry-run pipeline needs PyAV, OpenCV and NumPy in the interpreter named by `HINOMO_PYTHON`.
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
        job_id: "lama-job".into(),
        stage_id: "lama-stage".into(),
        spec: RunSpec {
            engine_id: "watermark-lama".into(),
            attempt: NonZeroU32::MIN,
            source_media: SourceMedia::new(source).unwrap(),
            output_path: output_name.into(),
            clip_range,
            private_mode: PrivateMode(false),
            params: params.as_object().unwrap().clone(),
        },
        work_root: work_root.into(),
        required_vram_mb: 4096,
        validation: ArtifactValidation::NonEmptyFile,
    }
}

fn dry_run_params() -> Value {
    json!({"mask_regions": [REGION], "crop_padding": PADDING, "dry_run_inpaint": true})
}

fn contains_file(root: &Path, name: &str) -> bool {
    fs::read_dir(root).unwrap().any(|entry| {
        let path = entry.unwrap().path();
        path.file_name().is_some_and(|value| value == name)
            || (path.is_dir() && contains_file(&path, name))
    })
}

#[tokio::test]
async fn invalid_payloads_are_rejected_with_invalid_input() {
    let root = tempfile::tempdir().unwrap();
    let file_source = root.path().join("not-a-video.mkv");
    fs::write(&file_source, b"not a video").unwrap();
    let region = json!([REGION]);
    let cases: Vec<(&str, PathBuf, Value)> = vec![
        ("out.mkv", file_source.clone(), json!({})),
        ("out.mkv", file_source.clone(), json!({"mask_regions": []})),
        (
            "out.mkv",
            file_source.clone(),
            json!({"mask_regions": "all"}),
        ),
        (
            "out.mkv",
            file_source.clone(),
            json!({"mask_regions": [[0.1, 0.1, 0.0, 0.2]]}),
        ),
        (
            "out.mkv",
            file_source.clone(),
            json!({"mask_regions": [[0.1, 0.1, 0.2, -0.2]]}),
        ),
        (
            "out.mkv",
            file_source.clone(),
            json!({"mask_regions": [[1.5, 0.1, 0.2, 0.2]]}),
        ),
        (
            "out.mkv",
            file_source.clone(),
            json!({"mask_regions": [[0.8, 0.1, 0.3, 0.2]]}),
        ),
        (
            "out.mkv",
            file_source.clone(),
            json!({"mask_regions": [[0.1, 0.8, 0.2, 0.3]]}),
        ),
        (
            "out.mkv",
            file_source.clone(),
            json!({"mask_regions": [[0.1, 0.1, 0.2]]}),
        ),
        (
            "out.mkv",
            file_source.clone(),
            json!({"mask_regions": [[true, 0.1, 0.2, 0.2]]}),
        ),
        (
            "out.mkv",
            file_source.clone(),
            json!({"mask_regions": region, "crop_padding": -1}),
        ),
        (
            "out.mkv",
            file_source.clone(),
            json!({"mask_regions": region, "crop_padding": "64"}),
        ),
        (
            "out.mkv",
            file_source.clone(),
            json!({"mask_regions": region, "device": "tpu"}),
        ),
        (
            "out.mkv",
            file_source.clone(),
            json!({"mask_regions": region, "dry_run_inpaint": "yes"}),
        ),
        (
            "out.avi",
            file_source.clone(),
            json!({"mask_regions": region}),
        ),
        (
            "out.mkv",
            root.path().to_path_buf(),
            json!({"mask_regions": region}),
        ),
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
async fn dry_run_pipeline_writes_lossless_and_h264_outputs_with_progress() {
    if !video_dependencies_available() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let source = make_source(root.path(), 24);
    for (name, codec) in [("out.mkv", "ffv1"), ("out.mp4", "h264")] {
        let report = supervisor()
            .execute(
                request(root.path(), &source, name, None, dry_run_params()),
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
        let progress: Vec<(u64, u64)> = report
            .events
            .iter()
            .filter_map(|event| match &event.body {
                EventBody::Progress { report } => Some((report.completed(), report.total().get())),
                _ => None,
            })
            .collect();
        assert_eq!(progress.last(), Some(&(24, 24)), "{progress:?}");
        assert!(progress.windows(2).all(|pair| pair[0].0 <= pair[1].0));

        let [x, y, w, h] = REGION.map(|value| value.to_string());
        let verified = run_tool(&[
            "verify",
            source.to_str().unwrap(),
            artifact.path().to_str().unwrap(),
            &x,
            &y,
            &w,
            &h,
            &PADDING.to_string(),
            codec,
        ]);
        assert!(verified.status.success(), "{name}: {verified:?}");
    }
}

#[tokio::test]
async fn dry_run_honours_clip_range() {
    if !video_dependencies_available() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let source = make_source(root.path(), 24);
    let clip = Some(ClipRange::new(250, 750).unwrap());
    let report = supervisor()
        .execute(
            request(root.path(), &source, "clip.mkv", clip, dry_run_params()),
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
async fn cancel_stops_the_frame_loop_and_removes_the_partial_output() {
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
        dry_run_params(),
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

#[test]
fn params_helper_builds_catalog_defaults() {
    let catalog = hinomo_runtime::catalog::EngineCatalog::builtin().unwrap();
    let defaults: Map<String, Value> = catalog
        .get("watermark-lama")
        .unwrap()
        .default_params
        .iter()
        .map(|(key, value)| (key.clone(), serde_json::to_value(value).unwrap()))
        .collect();
    assert_eq!(defaults["crop_padding"], 64);
    assert_eq!(defaults["dry_run_inpaint"], false);
}
