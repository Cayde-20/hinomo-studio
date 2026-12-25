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
        program: python(),
        args: vec![repository_path("engines/upscale-tspan/entrypoint.py").into_os_string()],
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
        job_id: "tspan-job".into(),
        stage_id: "upscaling".into(),
        spec: RunSpec {
            engine_id: "upscale-tspan".into(),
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

fn dry_run_params(scale: u32) -> Value {
    json!({
        "scale": scale,
        "tile_size": 512,
        "tile_overlap": 32,
        "dry_run_upscale": true
    })
}

fn contains_file(root: &Path, name: &str) -> bool {
    fs::read_dir(root).unwrap().any(|entry| {
        let path = entry.unwrap().path();
        path.file_name().is_some_and(|value| value == name)
            || (path.is_dir() && contains_file(&path, name))
    })
}

fn verify_upscaled_video(
    output: &Path,
    expected_codec: &str,
    expected_width: u32,
    expected_height: u32,
    expected_frames: u32,
) {
    let script = r#"
import av, sys
path, codec, w, h, frames = sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4]), int(sys.argv[5])
with av.open(path) as container:
    stream = container.streams.video[0]
    assert stream.codec_context.name == codec, stream.codec_context.name
    assert (stream.codec_context.width, stream.codec_context.height) == (w, h), (stream.codec_context.width, stream.codec_context.height)
    count = sum(1 for _ in container.decode(stream))
assert count == frames, (count, frames)
"#;
    let check = Command::new(python())
        .args([
            "-c",
            script,
            output.to_str().unwrap(),
            expected_codec,
            &expected_width.to_string(),
            &expected_height.to_string(),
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
        ("out.mkv", file_source.clone(), json!({"scale": 1})),
        ("out.mkv", file_source.clone(), json!({"scale": 3})),
        ("out.mkv", file_source.clone(), json!({"scale": "2"})),
        ("out.mkv", file_source.clone(), json!({"scale": true})),
        ("out.mkv", file_source.clone(), json!({"tile_size": 32})),
        ("out.mkv", file_source.clone(), json!({"tile_size": 4096})),
        ("out.mkv", file_source.clone(), json!({"tile_size": "512"})),
        (
            "out.mkv",
            file_source.clone(),
            json!({"tile_size": 512, "tile_overlap": -1}),
        ),
        (
            "out.mkv",
            file_source.clone(),
            json!({"tile_size": 512, "tile_overlap": 256}),
        ),
        (
            "out.mkv",
            file_source.clone(),
            json!({"tile_size": 128, "tile_overlap": 64}),
        ),
        ("out.mkv", file_source.clone(), json!({"device": "tpu"})),
        ("out.mkv", file_source.clone(), json!({"model_path": ""})),
        ("out.mkv", file_source.clone(), json!({"model_path": 123})),
        (
            "out.mkv",
            file_source.clone(),
            json!({"dry_run_upscale": "yes"}),
        ),
        ("out.avi", file_source.clone(), dry_run_params(2)),
        ("out.mkv", root.path().to_path_buf(), dry_run_params(2)),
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
async fn dry_run_upscale_writes_exact_2x_and_4x_ffv1_and_mp4_with_progress() {
    if !video_dependencies_available() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    // lama_video_tool creates 160x96 @ 24fps.
    let source = make_source(root.path(), 24);
    for (name, codec, scale, expected_w, expected_h) in [
        ("out2x.mkv", "ffv1", 2u32, 320u32, 192u32),
        ("out2x.mp4", "h264", 2u32, 320u32, 192u32),
        ("out4x.mkv", "ffv1", 4u32, 640u32, 384u32),
    ] {
        let report = supervisor()
            .execute(
                request(root.path(), &source, name, None, dry_run_params(scale)),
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
        verify_upscaled_video(artifact.path(), codec, expected_w, expected_h, 24);
    }
}

#[tokio::test]
async fn dry_run_upscale_honours_clip_range() {
    if !video_dependencies_available() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let source = make_source(root.path(), 24);
    let clip = Some(ClipRange::new(250, 750).unwrap());
    let report = supervisor()
        .execute(
            request(root.path(), &source, "clip.mkv", clip, dry_run_params(2)),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    let AttemptDisposition::Completed(artifact) = &report.disposition else {
        panic!("{:?}", report.disposition);
    };
    verify_upscaled_video(artifact.path(), "ffv1", 320, 192, 12);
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
        dry_run_params(2),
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
async fn missing_model_weights_reports_model_missing() {
    if !video_dependencies_available() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let source = make_source(root.path(), 4);
    let missing = root.path().join("nonexistent-tspan-2x.pth");
    let report = supervisor()
        .execute(
            request(
                root.path(),
                &source,
                "out.mkv",
                None,
                json!({
                    "scale": 2,
                    "tile_size": 512,
                    "tile_overlap": 32,
                    "model_path": missing.to_str().unwrap(),
                    "dry_run_upscale": false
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
                code: EngineErrorCode::ModelMissing,
                ..
            }
        ),
        "{:?}",
        report.disposition
    );
}

#[test]
fn catalog_defaults_match_tspan_engine() {
    let catalog = hinomo_runtime::catalog::EngineCatalog::builtin().unwrap();
    let entry = catalog.get("upscale-tspan").unwrap();
    assert_eq!(
        entry.entrypoint.as_deref(),
        Some("engines/upscale-tspan/entrypoint.py")
    );
    let defaults: Map<String, Value> = entry
        .default_params
        .iter()
        .map(|(k, v)| (k.clone(), serde_json::to_value(v).unwrap()))
        .collect();
    assert_eq!(defaults["scale"], 2);
    assert_eq!(defaults["tile_size"], 512);
    assert_eq!(defaults["tile_overlap"], 32);
    assert_eq!(defaults["dry_run_upscale"], false);
}

#[tokio::test]
async fn default_weight_download_respects_private_mode_and_allow_download_false() {
    if !video_dependencies_available() {
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let source = make_source(root.path(), 4);

    // 1) private_mode=true blocks auto-download and reports MODEL_MISSING.
    let mut priv_req = request(
        root.path(),
        &source,
        "priv.mkv",
        None,
        json!({
            "scale": 2,
            "tile_size": 512,
            "tile_overlap": 32,
            "dry_run_upscale": false
        }),
    );
    priv_req.spec.private_mode = PrivateMode(true);
    let priv_report = supervisor()
        .execute(priv_req, CancellationToken::new())
        .await
        .unwrap();
    assert!(
        matches!(
            &priv_report.disposition,
            AttemptDisposition::Failed {
                code: EngineErrorCode::ModelMissing,
                ..
            }
        ),
        "private_mode should report MODEL_MISSING: {:?}",
        priv_report.disposition
    );

    // 2) allow_download=false blocks auto-download and reports MODEL_MISSING.
    let nodl_report = supervisor()
        .execute(
            request(
                root.path(),
                &source,
                "nodl.mkv",
                None,
                json!({
                    "scale": 2,
                    "tile_size": 512,
                    "tile_overlap": 32,
                    "allow_download": false,
                    "dry_run_upscale": false
                }),
            ),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert!(
        matches!(
            &nodl_report.disposition,
            AttemptDisposition::Failed {
                code: EngineErrorCode::ModelMissing,
                ..
            }
        ),
        "allow_download=false should report MODEL_MISSING: {:?}",
        nodl_report.disposition
    );

    // 3) Invalid allow_download type fails with INVALID_INPUT.
    let invalid_report = supervisor()
        .execute(
            request(
                root.path(),
                &source,
                "bad.mkv",
                None,
                json!({"allow_download": "no"}),
            ),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert!(
        matches!(
            &invalid_report.disposition,
            AttemptDisposition::Failed {
                code: EngineErrorCode::InvalidInput,
                ..
            }
        ),
        "{:?}",
        invalid_report.disposition
    );

    // 4) HINOMO_OFFLINE=1 blocks auto-download without touching network.
    let offline_script = r#"
import importlib.util, os, pathlib, sys
entry_path, data_dir, source = sys.argv[1], sys.argv[2], sys.argv[3]
os.environ["HINOMO_DATA_DIR"] = data_dir
os.environ["HINOMO_OFFLINE"] = "1"
spec = importlib.util.spec_from_file_location("tspan_entry_off", entry_path)
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)
import numpy
try:
    mod.build_spandrel_upscaler({
        "source": pathlib.Path(source),
        "output": pathlib.Path(data_dir) / "out.mkv",
        "scale": 2,
        "tile_size": 512,
        "tile_overlap": 32,
        "device": "cpu",
        "model_path": None,
        "dry_run": False,
        "allow_download": True,
        "private_mode": False,
        "clip_range": None,
    }, numpy)
    raise AssertionError("expected MODEL_MISSING")
except mod.EngineFailure as exc:
    assert exc.code == "MODEL_MISSING", exc.code
"#;
    let offline_out = Command::new(python())
        .args([
            "-c",
            offline_script,
            repository_path("engines/upscale-tspan/entrypoint.py")
                .to_str()
                .unwrap(),
            root.path().to_str().unwrap(),
            source.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        offline_out.status.success(),
        "offline guard check failed:\n{}",
        String::from_utf8_lossy(&offline_out.stderr)
    );
}
