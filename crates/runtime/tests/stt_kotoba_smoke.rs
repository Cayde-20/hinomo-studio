use async_trait::async_trait;
use hinomo_core::{
    domain::{ClipRange, PrivateMode, SourceMedia},
    ipc::{EngineErrorCode, EventBody, RunSpec},
    translation::parse_stt_track_json,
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
        args: vec![repository_path("engines/stt-kotoba-whisper/entrypoint.py").into_os_string()],
    }
}

fn assert_dependencies_available() {
    let ok = Command::new(python())
        .args(["-c", "import av, numpy"])
        .output()
        .is_ok_and(|output| output.status.success());
    assert!(
        ok,
        "HINOMO_PYTHON must have av and numpy installed for STT smoke tests"
    );
}

fn make_av_source(dir: &Path, duration_secs: u32) -> PathBuf {
    let source = dir.join(format!("source-{duration_secs}s.mkv"));
    let output = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-nostdin",
            "-n",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=16000",
            "-t",
            &duration_secs.to_string(),
            "-c:a",
            "pcm_s16le",
        ])
        .arg(&source)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "ffmpeg failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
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
        job_id: "kotoba-job".into(),
        stage_id: "stt-kotoba".into(),
        spec: RunSpec {
            engine_id: "stt-kotoba-whisper".into(),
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
    let bad_source = root.path().join("dummy.wav");
    fs::write(&bad_source, b"dummy").unwrap();
    let cases = vec![
        ("out.srt", bad_source.clone(), json!({"dry_run_stt": true})),
        (
            "out.json",
            root.path().to_path_buf(),
            json!({"dry_run_stt": true}),
        ),
        (
            "out.json",
            bad_source.clone(),
            json!({"device": "tpu", "dry_run_stt": true}),
        ),
        (
            "out.json",
            bad_source.clone(),
            json!({"compute_type": "bf16_invalid", "dry_run_stt": true}),
        ),
        (
            "out.json",
            bad_source.clone(),
            json!({"language": "   ", "dry_run_stt": true}),
        ),
        (
            "out.json",
            bad_source.clone(),
            json!({"model_id": "", "dry_run_stt": true}),
        ),
        (
            "out.json",
            bad_source.clone(),
            json!({"dry_run_stt": "yes"}),
        ),
        (
            "out.json",
            bad_source.clone(),
            json!({"dry_run_stt": true, "dry_run_delay_ms": -1}),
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
async fn dry_run_outputs_subtitle_track_json_with_progress() {
    assert_dependencies_available();
    let root = tempfile::tempdir().unwrap();
    let source = make_av_source(root.path(), 4);
    let report = supervisor()
        .execute(
            request(
                root.path(),
                &source,
                "stt.json",
                None,
                json!({"dry_run_stt": true, "language": "ja"}),
            ),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    let AttemptDisposition::Completed(artifact) = &report.disposition else {
        panic!(
            "{:?}\n{}",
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
    assert!(!progress.is_empty());
    let last = *progress.last().unwrap();
    assert_eq!(last.0, last.1);
    assert!(progress.windows(2).all(|pair| pair[0].0 <= pair[1].0));

    let raw = fs::read(artifact.path()).unwrap();
    let track = parse_stt_track_json(&raw).unwrap();
    assert_eq!(track.language, "ja");
    assert!((2..=4).contains(&track.cues.len()), "{:?}", track.cues);
    assert_eq!(track.cues.first().unwrap().range.start_ms(), 0);
    assert_eq!(track.cues.last().unwrap().range.end_ms(), 4000);
}

#[tokio::test]
async fn dry_run_honours_clip_range() {
    assert_dependencies_available();
    let root = tempfile::tempdir().unwrap();
    let source = make_av_source(root.path(), 6);
    let clip = Some(ClipRange::new(1000, 3200).unwrap());
    let report = supervisor()
        .execute(
            request(
                root.path(),
                &source,
                "clip_stt.json",
                clip,
                json!({"dry_run_stt": true, "language": "ja"}),
            ),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    let AttemptDisposition::Completed(artifact) = &report.disposition else {
        panic!("{:?}", report.disposition);
    };
    let track = parse_stt_track_json(&fs::read(artifact.path()).unwrap()).unwrap();
    assert_eq!(track.cues.first().unwrap().range.start_ms(), 0);
    assert_eq!(track.cues.last().unwrap().range.end_ms(), 2200);
    assert!(track.cues.iter().all(|c| c.range.end_ms() <= 2200));
}

#[tokio::test]
async fn cancel_stops_dry_run_and_removes_partial_output() {
    assert_dependencies_available();
    let root = tempfile::tempdir().unwrap();
    let source = make_av_source(root.path(), 6);
    let (events, mut receiver) = broadcast::channel(64);
    let cancel = CancellationToken::new();
    let token = cancel.clone();
    let attempt = request(
        root.path(),
        &source,
        "cancelled_stt.json",
        None,
        json!({"dry_run_stt": true, "dry_run_delay_ms": 500, "language": "ja"}),
    );
    let worker = tokio::spawn(async move {
        supervisor()
            .execute_with_events(attempt, token, Some(events))
            .await
    });
    time::timeout(Duration::from_secs(30), async {
        loop {
            let event = receiver.recv().await.unwrap();
            if let EventBody::Progress { report } = event.body {
                if report.completed() >= 1 {
                    break;
                }
            }
        }
    })
    .await
    .unwrap();
    cancel.cancel();
    let report = time::timeout(Duration::from_secs(30), worker)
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
    assert!(!contains_file(root.path(), "cancelled_stt.json"));
}

#[tokio::test]
async fn non_dry_run_reports_model_missing_or_unsupported_when_uninstalled() {
    assert_dependencies_available();
    let root = tempfile::tempdir().unwrap();
    let source = make_av_source(root.path(), 2);
    let report = supervisor()
        .execute(
            request(
                root.path(),
                &source,
                "real_stt.json",
                None,
                json!({"dry_run_stt": false, "language": "ja"}),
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
fn catalog_defaults_match_kotoba_whisper_contract() {
    let catalog = hinomo_runtime::catalog::EngineCatalog::builtin().unwrap();
    let defaults: Map<String, Value> = catalog
        .get("stt-kotoba-whisper")
        .unwrap()
        .default_params
        .iter()
        .map(|(k, v)| (k.clone(), serde_json::to_value(v).unwrap()))
        .collect();
    assert_eq!(defaults["device"], "cuda");
    assert_eq!(defaults["compute_type"], "float16");
    assert_eq!(defaults["language"], "ja");
    assert_eq!(
        defaults["model_id"],
        "kotoba-tech/kotoba-whisper-v2.0-faster"
    );
    assert_eq!(defaults["dry_run_stt"], false);
}
