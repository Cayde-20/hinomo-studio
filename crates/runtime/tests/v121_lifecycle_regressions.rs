use async_trait::async_trait;
use hinomo_core::{
    domain::{
        ClipRange, Job, PrivateMode, SourceMedia, Stage, StageOrder, SubtitleCue, SubtitleTrack,
    },
    ipc::{EngineErrorCode, EventBody},
    job::JobState,
};
use hinomo_runtime::{
    persistence::SqliteStore,
    scheduler::{JobRequest, NoCompletionHook, Scheduler, SubmitOptions, VideoStage},
    supervisor::{
        ArtifactValidation, AttemptDisposition, EngineCommand, GpuMonitor, RecoveryError,
        Supervisor, SupervisorConfig,
    },
    translate::{
        TranslateError, TranslationEndpoint, TranslationPlan, TranslationRequest,
        TranslationResponse, TranslationService, TranslationTransport,
    },
};
use serde_json::{json, Value};
use std::{fs, num::NonZeroUsize, path::Path, sync::Arc, time::Duration};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

struct ReadyGpu;
#[async_trait]
impl GpuMonitor for ReadyGpu {
    async fn available_vram_mb(&self) -> Result<u64, RecoveryError> {
        Ok(16384)
    }
}

#[derive(Default)]
struct PendingTranslation {
    started: tokio::sync::Notify,
    dropped: CancellationToken,
}
#[async_trait]
impl TranslationTransport for PendingTranslation {
    async fn complete(
        &self,
        _: TranslationRequest<'_>,
    ) -> Result<TranslationResponse, TranslateError> {
        let _guard = self.dropped.clone().drop_guard();
        self.started.notify_one();
        std::future::pending().await
    }
}

fn setup(
    root: &Path,
    options: Value,
    private: bool,
) -> (
    Scheduler,
    Arc<SqliteStore>,
    JobRequest,
    Arc<PendingTranslation>,
) {
    let source = root.join("original.mp4");
    fs::write(&source, b"source").unwrap();
    let db = Arc::new(SqliteStore::open(&root.join("jobs.sqlite")).unwrap());
    let transport = Arc::new(PendingTranslation::default());
    let scheduler = Scheduler::new(
        Supervisor::new(Arc::new(ReadyGpu), SupervisorConfig::default()),
        TranslationService::new(transport.clone(), Duration::from_secs(60)),
        db.clone(),
        &root.join("normal"),
        &root.join("private"),
        Arc::new(NoCompletionHook),
    )
    .unwrap();
    let stage = Stage::WatermarkRemoval;
    let request = JobRequest {
        job: Job {
            id: "regression".into(),
            source_media: SourceMedia::new(source).unwrap(),
            clip_range: None,
            stage_order: StageOrder::new(vec![stage]).unwrap(),
            output_directory: root.join("out"),
            private_mode: PrivateMode(private),
        },
        stages: vec![VideoStage {
            stage,
            stage_id: "video".into(),
            engine_id: "mock".into(),
            command: EngineCommand {
                env: Default::default(),
                program: std::env::var_os("HINOMO_PYTHON")
                    .unwrap_or_else(|| "python".into())
                    .into(),
                args: vec![
                    Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("../../tests/fixtures/mock_engine.py")
                        .canonicalize()
                        .unwrap()
                        .into_os_string(),
                    "--serve".into(),
                ],
            },
            artifact_name: "artifact.mkv".into(),
            params: options.as_object().unwrap().clone(),
            backoff: Default::default(),
            required_vram_mb: 1024,
            validation: ArtifactValidation::NonEmptyFile,
        }],
        translation: None,
        stt: None,
        stt_translation: None,
        subtitle_output: None,
        priority: 0,
    };
    (scheduler, db, request, transport)
}

fn assert_unpublished(root: &Path) {
    let output = root.join("out");
    assert!(!output.exists() || fs::read_dir(output).unwrap().next().is_none());
    assert_eq!(fs::read(root.join("original.mp4")).unwrap(), b"source");
}

#[tokio::test]
async fn duplicate_result_and_nonzero_exit_never_commit_a_checkpoint() {
    for options in [
        json!({"duplicate_result":true}),
        json!({"exit_after_result":true}),
    ] {
        let root = tempfile::tempdir().unwrap();
        let (scheduler, db, request, _) = setup(root.path(), options, false);
        let result = scheduler.submit(request).wait().await.unwrap();
        assert_eq!(result.state, JobState::Failed);
        assert!(result.outputs.is_empty());
        assert_eq!(result.attempts.len(), 1);
        let attempt = &result.attempts[0];
        assert!(matches!(
            attempt.disposition,
            AttemptDisposition::Failed {
                code: EngineErrorCode::EngineCrash,
                ..
            }
        ));
        assert_eq!(
            attempt
                .events
                .iter()
                .filter(|e| matches!(e.body, EventBody::Result { .. }))
                .count(),
            1
        );
        assert_eq!(
            db.job_state("regression").unwrap().as_deref(),
            Some("failed")
        );
        assert!(db.checkpoints("regression").unwrap().is_empty());
        assert_unpublished(root.path());
    }
}

#[tokio::test]
async fn retired_results_before_and_after_current_result_never_replace_it() {
    let root = tempfile::tempdir().unwrap();
    let (scheduler, db, request, _) = setup(
        root.path(),
        json!({"mode":"stale_attempt","late_stale_result":true}),
        false,
    );
    let result = scheduler.submit(request).wait().await.unwrap();
    assert_eq!(result.state, JobState::Completed);
    let attempt = &result.attempts[0];
    assert_eq!(attempt.stale_events, 2);
    assert!(attempt
        .events
        .iter()
        .all(|e| e.header.attempt_id == attempt.attempt_id));
    assert!(matches!(
        attempt.events.last().unwrap().body,
        EventBody::Result { .. }
    ));
    assert_eq!(result.outputs.len(), 1);
    assert_eq!(
        fs::read(&result.outputs[0].path).unwrap(),
        b"hinomo mock artifact\n"
    );
    assert_eq!(
        db.job_state("regression").unwrap().as_deref(),
        Some("completed")
    );
}

#[tokio::test]
async fn private_partial_write_is_removed_on_crash_and_cancel() {
    for mode in ["crash", "slow_stage"] {
        let root = tempfile::tempdir().unwrap();
        let (scheduler, db, request, _) = setup(
            root.path(),
            json!({"mode":mode,"partial_output":true}),
            true,
        );
        let private = root.path().join("private");
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let handle = scheduler.submit_with_options(
            request,
            SubmitOptions {
                progress: Some(tx),
                final_encode: None,
            },
        );
        let update = timeout(Duration::from_secs(5), rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!((update.completed, update.total), (1, 2));
        assert!(update.message.is_none());
        if mode == "slow_stage" {
            handle.cancel();
        }
        let result = handle.wait().await.unwrap();
        assert_eq!(
            result.state,
            if mode == "crash" {
                JobState::Failed
            } else {
                JobState::Cancelled
            }
        );
        assert!(result.outputs.is_empty());
        let attempt = &result.attempts[0];
        assert!(attempt.tree_terminated);
        assert!(attempt.stderr_bytes > 0 && attempt.stderr_tail.is_empty());
        assert!(!format!("{:?}", attempt.events).contains("original.mp4"));
        assert_eq!(db.job_count().unwrap(), 0);
        assert_eq!(scheduler.private_jobs().unwrap(), 0);
        assert!(!fs::read_dir(private)
            .unwrap()
            .any(|e| e.unwrap().path().is_dir()));
        assert_unpublished(root.path());
    }
}

// v1.4.0 may allow the subtitle branch to finish independently.
#[tokio::test]
async fn characterization_current_behavior_video_failure_cancels_pending_translation() {
    let root = tempfile::tempdir().unwrap();
    let (scheduler, _, mut request, transport) = setup(root.path(), json!({"mode":"crash"}), false);
    request.translation = Some(TranslationPlan {
        track: SubtitleTrack {
            language: "ja".into(),
            cues: vec![SubtitleCue {
                range: ClipRange::new(0, 1000).unwrap(),
                text: "original".into(),
            }],
        },
        target_language: "ko".into(),
        dictionary: Default::default(),
        chunk_lines: NonZeroUsize::MIN,
        overlap: 0,
        remote: Some(
            TranslationEndpoint::new(
                "https://translation.invalid/v1/chat/completions",
                "mock",
                None,
            )
            .unwrap(),
        ),
        local: None,
        local_required_vram_mb: 0,
        approval: None,
        local_only: false,
    });
    let handle = scheduler.submit(request);
    timeout(Duration::from_secs(5), transport.started.notified())
        .await
        .unwrap();
    let result = timeout(Duration::from_secs(8), handle.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(result.state, JobState::Failed);
    assert!(transport.dropped.is_cancelled());
    assert!(result.subtitle_track.is_none() && result.outputs.is_empty());
    assert_unpublished(root.path());
}
