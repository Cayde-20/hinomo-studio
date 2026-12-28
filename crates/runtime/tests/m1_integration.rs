use async_trait::async_trait;
use hinomo_core::{
    domain::{
        ClipRange, Job, MaskPreset, PrivateMode, SourceMedia, Stage, StageOrder, SubtitleCue,
        SubtitleTrack, TermDictionary, TranslationLocation,
    },
    ipc::{EngineErrorCode, EventBody, RunSpec},
    job::JobState,
};
use hinomo_runtime::{
    keyring::{MemorySecretStore, SecretStore},
    persistence::SqliteStore,
    privacy::PrivateWorkspaces,
    scheduler::{CompletionHook, JobRequest, Scheduler, VideoStage},
    supervisor::{
        wait_for_vram, ArtifactValidation, AttemptDisposition, AttemptRequest, EngineCommand,
        GpuMonitor, RecoveryError, Supervisor, SupervisorConfig,
    },
    translate::{
        SessionApproval, TranslateError, TranslationEndpoint, TranslationPlan, TranslationRequest,
        TranslationResponse, TranslationService, TranslationTransport,
    },
};
use serde_json::{json, Map, Value};
use std::{
    ffi::OsString,
    fs,
    num::{NonZeroU32, NonZeroUsize},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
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

fn config() -> SupervisorConfig {
    SupervisorConfig {
        cancel_grace: Duration::from_millis(150),
        io_timeout: Duration::from_secs(4),
        recovery_timeout: Duration::from_millis(180),
        recovery_interval: Duration::from_millis(20),
        attempt_timeout: Some(Duration::from_secs(10)),
        stderr_capacity: 16 * 1024,
    }
}
fn supervisor() -> Supervisor {
    Supervisor::new(Arc::new(ReadyGpu), config())
}
fn fixture_command() -> EngineCommand {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/mock_engine.py")
        .canonicalize()
        .unwrap();
    EngineCommand {
        env: Default::default(),
        program: std::env::var_os("HINOMO_PYTHON")
            .map(PathBuf::from)
            .unwrap_or_else(|| "python".into()),
        args: vec![fixture.into_os_string(), OsString::from("--serve")],
    }
}
fn params(value: Value) -> Map<String, Value> {
    value.as_object().unwrap().clone()
}
fn source(root: &Path) -> SourceMedia {
    let path = root.join("synthetic-source.mp4");
    if !path.exists() {
        fs::write(&path, b"fixture source").unwrap();
    }
    SourceMedia::new(path).unwrap()
}
fn attempt(root: &Path, options: Value, private: bool) -> AttemptRequest {
    AttemptRequest {
        command: fixture_command(),
        job_id: "fixture-job".into(),
        stage_id: "fixture-stage".into(),
        spec: RunSpec {
            engine_id: "mock".into(),
            attempt: NonZeroU32::MIN,
            source_media: source(root),
            output_path: "artifact.mkv".into(),
            clip_range: None,
            private_mode: PrivateMode(private),
            params: params(options),
        },
        work_root: root.into(),
        required_vram_mb: 1024,
        validation: ArtifactValidation::NonEmptyFile,
    }
}

#[tokio::test]
async fn m1_noise_and_flood() {
    let root = tempfile::tempdir().unwrap();
    let report = supervisor()
        .execute(
            attempt(root.path(), json!({"mode":"noise_and_flood"}), false),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert!(
        matches!(report.disposition, AttemptDisposition::Completed(_)),
        "{report:?}"
    );
    assert!(report.stderr_bytes >= 3 * 1024 * 1024);
    assert_eq!(report.stderr_tail.len(), config().stderr_capacity);
    assert!(report.tree_terminated && report.available_before_mb.is_some());
}

#[tokio::test]
async fn final_minor_02_blank_engine_id_rejected_before_spawn() {
    use hinomo_runtime::{scheduler::SchedulerError, supervisor::SupervisorError};
    let root = tempfile::tempdir().unwrap();
    let (scheduler, db, _) = scheduler(root.path(), Arc::new(Transport::default()));
    for id in ["", " \t\n"] {
        let mut direct = attempt(root.path(), json!({"mode":"success"}), false);
        direct.spec.engine_id = id.into();
        direct.command.program = root.path().join("nonexistent-engine");
        assert!(matches!(
            supervisor().execute(direct, CancellationToken::new()).await,
            Err(SupervisorError::InvalidRequest)
        ));

        let mut stage = video(Stage::Upscaling, "one", json!({"mode":"success"}));
        stage.engine_id = id.into();
        stage.command.program = root.path().join("nonexistent-engine");
        assert!(matches!(
            scheduler
                .submit(job(root.path(), "blank-id", vec![stage], None, false, 0))
                .wait()
                .await,
            Err(SchedulerError::InvalidJob)
        ));
    }
    assert_eq!(db.job_count().unwrap(), 0);
    assert_eq!(
        fs::read_dir(root.path().join("normal"))
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().unwrap().is_dir())
            .count(),
        0
    );
}

#[cfg(windows)]
fn running(pid: u32) -> bool {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, GetLastError},
        System::Threading::{OpenProcess, WaitForSingleObject},
    };
    unsafe {
        let handle = OpenProcess(0x00100000, 0, pid);
        if handle.is_null() {
            assert_eq!(GetLastError(), 87, "could not inspect PID {pid}");
            return false;
        }
        let status = WaitForSingleObject(handle, 0);
        CloseHandle(handle);
        assert!(matches!(status, 0 | 258));
        status == 258
    }
}
#[cfg(unix)]
fn running(pid: u32) -> bool {
    #[cfg(target_os = "linux")]
    if fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|stat| {
            stat.rsplit_once(") ")
                .map(|(_, rest)| rest.starts_with('Z'))
        })
        .unwrap_or(false)
    {
        return false;
    }
    unsafe { libc::kill(pid as i32, 0) == 0 }
}

#[tokio::test]
async fn m1_hang_cancel_kills_child_and_grandchild() {
    let root = tempfile::tempdir().unwrap();
    let (events, mut receiver) = broadcast::channel(32);
    let cancel = CancellationToken::new();
    let token = cancel.clone();
    let request = attempt(root.path(), json!({"mode":"hang_cancel"}), false);
    let worker = tokio::spawn(async move {
        supervisor()
            .execute_with_events(request, token, Some(events))
            .await
    });
    let message = time::timeout(Duration::from_secs(5), async {
        loop {
            let event = receiver.recv().await.unwrap();
            if let EventBody::Warning { message } = event.body {
                break message;
            }
        }
    })
    .await
    .unwrap();
    let (child, grandchild) = message.split_once(';').unwrap();
    let child: u32 = child.strip_prefix("child_pid=").unwrap().parse().unwrap();
    let grandchild: u32 = grandchild
        .strip_prefix("grandchild_pid=")
        .unwrap()
        .parse()
        .unwrap();
    assert_ne!(child, grandchild);
    assert!(running(child) && running(grandchild));
    cancel.cancel();
    let report = time::timeout(Duration::from_secs(8), worker)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(report.disposition, AttemptDisposition::Cancelled);
    assert!(report.tree_terminated);
    assert!(!running(child), "remaining child PID {child}");
    assert!(
        !running(grandchild),
        "remaining grandchild PID {grandchild}"
    );
}

#[tokio::test]
async fn m1_crash_and_bad_artifact_reject_completion() {
    let root = tempfile::tempdir().unwrap();
    for options in [
        json!({"mode":"crash"}),
        json!({"mode":"crash","truncated_ndjson":true}),
        json!({"mode":"bad_artifact"}),
        json!({"mode":"bad_artifact","empty_artifact":true}),
        json!({"mode":"bad_artifact","escaped_artifact":true}),
        json!({"mode":"success","exit_after_result":true}),
    ] {
        let report = supervisor()
            .execute(
                attempt(root.path(), options.clone(), false),
                CancellationToken::new(),
            )
            .await
            .unwrap();
        assert!(
            matches!(
                report.disposition,
                AttemptDisposition::Failed {
                    code: EngineErrorCode::EngineCrash,
                    ..
                }
            ),
            "{options}: {report:?}"
        );
        assert!(report.tree_terminated);
        if options["exit_after_result"] == true {
            let EventBody::Result { artifact_path } = &report.events.last().unwrap().body else {
                panic!("expected a result before the nonzero exit");
            };
            assert_eq!(fs::read(artifact_path).unwrap(), b"hinomo mock artifact\n");
            assert!(matches!(report.disposition, AttemptDisposition::Failed {
                ref message, ..
            } if message == "Stage completion gate rejected the attempt"));
        }
        assert_eq!(
            fs::read(root.path().join("synthetic-source.mp4")).unwrap(),
            b"fixture source"
        );
    }
}

#[tokio::test]
async fn m1_stale_attempt_is_discarded() {
    let root = tempfile::tempdir().unwrap();
    let report = supervisor()
        .execute(
            attempt(root.path(), json!({"mode":"stale_attempt"}), false),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert!(matches!(
        report.disposition,
        AttemptDisposition::Completed(_)
    ));
    assert_eq!(report.stale_events, 1);
    assert!(report
        .events
        .iter()
        .all(|event| event.header.attempt_id == report.attempt_id));
}

#[derive(Clone, Debug)]
struct Call {
    location: TranslationLocation,
    index: usize,
    started: Instant,
    finished: Instant,
}
#[derive(Default)]
struct Transport {
    calls: Mutex<Vec<Call>>,
    fail_all: bool,
    parallel: bool,
}
#[async_trait]
impl TranslationTransport for Transport {
    async fn complete(
        &self,
        request: TranslationRequest<'_>,
    ) -> Result<TranslationResponse, TranslateError> {
        let started = Instant::now();
        let location = request.endpoint.location();
        let index = request.chunk.start_index;
        let delay = if self.parallel {
            match (location, index) {
                (TranslationLocation::Remote, 0) => 1100,
                (TranslationLocation::Remote, 1) => 60,
                (TranslationLocation::Remote, _) => 120,
                (TranslationLocation::Local, _) => 150,
            }
        } else {
            30
        };
        time::sleep(Duration::from_millis(delay)).await;
        self.calls.lock().unwrap().push(Call {
            location,
            index,
            started,
            finished: Instant::now(),
        });
        if self.fail_all {
            return Err(TranslateError::Transport);
        }
        if self.parallel && location == TranslationLocation::Remote && index == 1 {
            return Ok(TranslationResponse {
                text: None,
                explicit_refusal: true,
            });
        }
        Ok(TranslationResponse {
            text: Some(
                request
                    .chunk
                    .lines
                    .iter()
                    .enumerate()
                    .map(|(offset, _)| format!("translated {}", index + offset))
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
            explicit_refusal: false,
        })
    }
}
#[derive(Default)]
struct Hook(Mutex<Vec<(String, Instant)>>);
impl CompletionHook for Hook {
    fn completed(&self, id: &str) {
        self.0.lock().unwrap().push((id.into(), Instant::now()));
    }
}

fn scheduler(root: &Path, transport: Arc<Transport>) -> (Scheduler, Arc<SqliteStore>, Arc<Hook>) {
    let db = Arc::new(SqliteStore::open(&root.join("jobs.db")).unwrap());
    let hook = Arc::new(Hook::default());
    let scheduler = Scheduler::new(
        supervisor(),
        TranslationService::new(transport, Duration::from_secs(5)),
        db.clone(),
        &root.join("normal"),
        &root.join("private"),
        hook.clone(),
    )
    .unwrap();
    (scheduler, db, hook)
}
fn video(stage: Stage, id: &str, options: Value) -> VideoStage {
    VideoStage {
        stage,
        stage_id: id.into(),
        engine_id: "mock".into(),
        command: fixture_command(),
        artifact_name: "artifact.mkv".into(),
        params: params(options),
        backoff: Default::default(),
        required_vram_mb: 1024,
        validation: ArtifactValidation::NonEmptyFile,
    }
}
fn job(
    root: &Path,
    id: &str,
    stages: Vec<VideoStage>,
    translation: Option<TranslationPlan>,
    private: bool,
    priority: i32,
) -> JobRequest {
    let directory = root.join(format!("output-{id}"));
    JobRequest {
        job: Job {
            id: id.into(),
            source_media: source(root),
            clip_range: None,
            stage_order: StageOrder::new(stages.iter().map(|stage| stage.stage).collect()).unwrap(),
            output_directory: directory,
            private_mode: PrivateMode(private),
        },
        stages,
        translation,
        stt: None,
        stt_translation: None,
        subtitle_output: None,
        priority,
    }
}
fn endpoint(address: &str) -> TranslationEndpoint {
    TranslationEndpoint::new(address, "fixture-model", None).unwrap()
}
fn plan(count: usize) -> TranslationPlan {
    TranslationPlan {
        track: SubtitleTrack {
            language: "ja".into(),
            cues: (0..count)
                .map(|index| SubtitleCue {
                    range: ClipRange::new(index as u64 * 1000, (index as u64 + 1) * 1000).unwrap(),
                    text: format!("original {index}"),
                })
                .collect(),
        },
        target_language: "ko".into(),
        dictionary: TermDictionary::default(),
        chunk_lines: NonZeroUsize::MIN,
        overlap: 1,
        remote: Some(endpoint("https://translation.invalid/v1/chat/completions")),
        local: Some(endpoint("http://127.0.0.1:12345/v1/chat/completions")),
        local_required_vram_mb: 1024,
        approval: None,
        local_only: false,
    }
}
async fn wait_for(mut condition: impl FnMut() -> bool) {
    time::timeout(Duration::from_secs(5), async {
        while !condition() {
            time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn m1_oom_backoff_failure_and_next_job() {
    let root = tempfile::tempdir().unwrap();
    let (scheduler, db, hook) = scheduler(root.path(), Arc::new(Transport::default()));
    let handled = scheduler.submit(job(root.path(), "retry", vec![video(Stage::WatermarkRemoval, "one", json!({"mode":"oom_once","tile_size":512,"batch_size":8,"expected_backoff":{"tile_size":256,"batch_size":4}}))], None, false, 0)).wait().await.unwrap();
    assert_eq!(handled.state, JobState::Completed);
    assert_eq!(handled.attempts.len(), 2);
    assert_ne!(
        handled.attempts[0].attempt_id,
        handled.attempts[1].attempt_id
    );
    assert!(matches!(
        handled.attempts[0].disposition,
        AttemptDisposition::Failed {
            code: EngineErrorCode::Oom,
            ..
        }
    ));
    assert!(db.checkpoints("retry").unwrap().is_empty());
    scheduler.pause();
    let failed = scheduler.submit(job(
        root.path(),
        "failed",
        vec![
            video(Stage::WatermarkRemoval, "one", json!({"mode":"success"})),
            video(
                Stage::MosaicRestoration,
                "two",
                json!({"mode":"oom_once","always_oom":true,"tile_size":512,"batch_size":8}),
            ),
        ],
        None,
        false,
        10,
    ));
    let next = scheduler.submit(job(
        root.path(),
        "next",
        vec![video(Stage::Upscaling, "one", json!({"mode":"success"}))],
        None,
        false,
        0,
    ));
    wait_for(|| {
        db.job_state("failed").unwrap().as_deref() == Some("running")
            && db.job_state("next").unwrap().as_deref() == Some("running")
    })
    .await;
    assert!(db.checkpoints("failed").unwrap().is_empty());
    scheduler.resume();
    let failed = failed.wait().await.unwrap();
    let next = next.wait().await.unwrap();
    assert_eq!(failed.state, JobState::Failed);
    assert_eq!(failed.attempts.len(), 3);
    assert!(matches!(
        failed.attempts[2].disposition,
        AttemptDisposition::Failed {
            code: EngineErrorCode::Oom,
            ..
        }
    ));
    let saved = db.checkpoints("failed").unwrap();
    assert_eq!(saved.len(), 1);
    assert!(saved[0].path.is_file());
    assert_eq!(next.state, JobState::Completed);
    assert!(next.attempts[0].started_at >= failed.attempts[2].finished_at);
    assert!(!hook.0.lock().unwrap().iter().any(|(id, _)| id == "failed"));
    let resumed = scheduler
        .submit(job(
            root.path(),
            "failed",
            vec![
                video(Stage::WatermarkRemoval, "one", json!({"mode":"success"})),
                video(
                    Stage::MosaicRestoration,
                    "two",
                    json!({"mode":"oom_once","always_oom":true,"tile_size":512,"batch_size":8}),
                ),
            ],
            None,
            false,
            0,
        ))
        .wait()
        .await
        .unwrap();
    assert_eq!(resumed.state, JobState::Failed);
    assert_eq!(
        resumed.attempts.len(),
        2,
        "a validated Checkpoint must be reused"
    );
    assert_eq!(db.checkpoints("failed").unwrap(), saved);
    let changed_plan = scheduler
        .submit(job(
            root.path(),
            "failed",
            vec![
                video(
                    Stage::WatermarkRemoval,
                    "one",
                    json!({"mode":"success","changed":true}),
                ),
                video(
                    Stage::MosaicRestoration,
                    "two",
                    json!({"mode":"oom_once","always_oom":true,"tile_size":512,"batch_size":8}),
                ),
            ],
            None,
            false,
            0,
        ))
        .wait()
        .await;
    assert!(
        changed_plan.is_err(),
        "a changed Engine plan cannot reuse the same Job checkpoint"
    );
    fs::remove_file(&saved[0].path).unwrap();
    let orphan_workspace = root
        .path()
        .join("normal")
        .join(uuid::Uuid::new_v4().to_string());
    fs::create_dir(&orphan_workspace).unwrap();
    let interrupted_workspace = root
        .path()
        .join("normal")
        .join(uuid::Uuid::new_v4().to_string());
    fs::create_dir(&interrupted_workspace).unwrap();
    let interrupted = job(
        root.path(),
        "interrupted",
        vec![video(Stage::Upscaling, "one", json!({"mode":"success"}))],
        None,
        false,
        0,
    );
    db.begin(&interrupted.job, &interrupted_workspace).unwrap();
    let recovered = db
        .reconcile_workspaces(&root.path().join("normal"))
        .unwrap();
    assert_eq!(recovered.invalid_checkpoints, 1);
    assert!(recovered.interrupted_jobs.contains(&"interrupted".into()));
    assert!(recovered
        .orphan_artifacts
        .iter()
        .any(|path| path.canonicalize().unwrap() == orphan_workspace.canonicalize().unwrap()));
    assert_eq!(
        db.job_state("interrupted").unwrap().as_deref(),
        Some("interrupted")
    );
}

#[tokio::test]
async fn m1_private_mode_and_translation_fallback() {
    let root = tempfile::tempdir().unwrap();
    let transport = Arc::new(Transport {
        fail_all: true,
        ..Default::default()
    });
    let (scheduler, db, _) = scheduler(root.path(), transport.clone());
    let private = scheduler.submit(job(
        root.path(),
        "private",
        vec![video(
            Stage::WatermarkRemoval,
            "one",
            json!({"mode":"slow_stage","duration_ms":300,"emit_source_diagnostic":true}),
        )],
        Some(plan(1)),
        true,
        0,
    ));
    wait_for(|| {
        fs::read_dir(root.path().join("private"))
            .unwrap()
            .any(|entry| entry.unwrap().file_type().unwrap().is_dir())
    })
    .await;
    assert_eq!(db.job_count().unwrap(), 0);
    assert_eq!(scheduler.private_jobs().unwrap(), 1);
    let result = private.wait().await.unwrap();
    assert_eq!(result.state, JobState::Completed);
    assert_eq!(result.untranslated_count, 1);
    assert_eq!(result.untranslated_warning(), Some(1));
    let original_track = result.subtitle_track.unwrap();
    assert_eq!(original_track.cues[0].text, "original 0");
    assert_eq!(original_track.language, "ja");
    assert_eq!(db.job_count().unwrap(), 0);
    assert_eq!(scheduler.private_jobs().unwrap(), 0);
    assert!(!fs::read_dir(root.path().join("private"))
        .unwrap()
        .any(|entry| entry.unwrap().file_type().unwrap().is_dir()));
    assert!(result.attempts[0].stderr_bytes > 0 && result.attempts[0].stderr_tail.is_empty());
    assert!(!format!("{:?}", result.attempts[0].events).contains("synthetic-source"));
    assert_eq!(
        transport
            .calls
            .lock()
            .unwrap()
            .iter()
            .map(|call| call.location)
            .collect::<Vec<_>>(),
        [TranslationLocation::Local]
    );
    let cancelled = scheduler.submit(job(
        root.path(),
        "private-cancel",
        vec![video(
            Stage::WatermarkRemoval,
            "one",
            json!({"mode":"slow_stage","duration_ms":5000}),
        )],
        None,
        true,
        0,
    ));
    wait_for(|| scheduler.private_jobs().unwrap() == 1).await;
    cancelled.cancel();
    assert_eq!(cancelled.wait().await.unwrap().state, JobState::Cancelled);
    assert_eq!(scheduler.private_jobs().unwrap(), 0);
    assert_eq!(db.job_count().unwrap(), 0);
    assert!(!fs::read_dir(root.path().join("private"))
        .unwrap()
        .any(|entry| entry.unwrap().file_type().unwrap().is_dir()));
    let mut approved = plan(1);
    approved.approval = Some(SessionApproval::explicitly_approve(
        "approved",
        approved.remote.as_ref().unwrap(),
    ));
    assert!(
        approved
            .policy("approved", PrivateMode(true))
            .unwrap()
            .session_remote_approved
    );
    assert!(
        !approved
            .policy("other", PrivateMode(true))
            .unwrap()
            .session_remote_approved
    );
    approved.remote = Some(endpoint("https://other.invalid/v1/chat/completions"));
    assert!(
        !approved
            .policy("approved", PrivateMode(true))
            .unwrap()
            .session_remote_approved
    );
    for host in [
        "http://localhost:8000/v1/chat/completions",
        "http://[::1]:8000/v1/chat/completions",
    ] {
        assert_eq!(endpoint(host).location(), TranslationLocation::Local);
    }
    assert!(TranslationEndpoint::new(
        "http://localhost.invalid/v1/chat/completions",
        "fixture-model",
        None
    )
    .is_err());
    let normal = scheduler
        .submit(job(
            root.path(),
            "double-failure",
            Vec::new(),
            Some(plan(1)),
            false,
            0,
        ))
        .wait()
        .await
        .unwrap();
    assert_eq!(normal.state, JobState::Completed);
    assert_eq!(normal.untranslated_count, 1);
    let original_track = normal.subtitle_track.unwrap();
    assert_eq!(original_track.cues[0].text, "original 0");
    assert_eq!(original_track.language, "ja");
    assert_eq!(
        transport
            .calls
            .lock()
            .unwrap()
            .iter()
            .map(|call| call.location)
            .collect::<Vec<_>>(),
        [
            TranslationLocation::Local,
            TranslationLocation::Remote,
            TranslationLocation::Local
        ]
    );
    let manager = PrivateWorkspaces::new(root.path().join("private")).unwrap();
    let active = manager.create().unwrap();
    let orphan = root
        .path()
        .join("private")
        .join(uuid::Uuid::new_v4().to_string());
    fs::create_dir(&orphan).unwrap();
    fs::copy(
        active.path().join(".hinomo-private-session"),
        orphan.join(".hinomo-private-session"),
    )
    .unwrap();
    fs::write(orphan.join(".active"), []).unwrap();
    assert_eq!(manager.cleanup_orphans().unwrap(), 1);
    assert!(active.path().exists());
    assert!(!orphan.exists());
    drop(active);
    let secrets = MemorySecretStore::default();
    secrets.set("test-id", "synthetic-test-value").unwrap();
    assert!(secrets.get("test-id").unwrap().is_some());
    secrets.delete("test-id").unwrap();
    assert!(secrets.get("test-id").unwrap().is_none());
    db.save_mask_preset(&MaskPreset {
        name: "fixture".into(),
        regions: vec![],
    })
    .unwrap();
    assert!(db.mask_preset("fixture").unwrap().is_some());
    db.save_term_dictionary("fixture", &TermDictionary::default())
        .unwrap();
    assert!(db.term_dictionary("fixture").unwrap().is_some());
    verify_http_redirect_policy().await;
}

fn pending_workspace_fixture(
    root: &Path,
    protected: impl Fn(
        &Path,
    ) -> (
        hinomo_core::domain::Job,
        Vec<hinomo_core::domain::OutputArtifact>,
        JobState,
    ),
) -> (PathBuf, PathBuf, PathBuf, SqliteStore) {
    let original_root = root.join("original-root");
    let other_root = root.join("other-root");
    fs::create_dir_all(&original_root).unwrap();
    fs::create_dir_all(&other_root).unwrap();
    let old_workspace = original_root.join(uuid::Uuid::new_v4().to_string());
    fs::create_dir(&old_workspace).unwrap();
    fs::write(old_workspace.join("checkpoint.mkv"), b"saved").unwrap();
    let db_path = root.join("jobs.db");
    let db = SqliteStore::open(&db_path).unwrap();
    let stage = || vec![video(Stage::Upscaling, "one", json!({"mode":"success"}))];
    let old_job = job(root, "old-job", stage(), None, false, 0);
    db.begin(&old_job.job, &old_workspace).unwrap();
    db.finish("old-job", JobState::Completed, &[], 0).unwrap();

    let (other_job, outputs, state) = protected(&old_workspace);
    let other_workspace = other_root.join(uuid::Uuid::new_v4().to_string());
    db.begin(&other_job, &other_workspace).unwrap();
    if state != JobState::Running {
        db.finish(&other_job.id, state, &outputs, 0).unwrap();
    }
    (original_root, old_workspace, db_path, db)
}

fn cleanup_pending(db_path: &Path, id: &str) -> bool {
    rusqlite::Connection::open(db_path)
        .unwrap()
        .query_row(
            "SELECT cleanup_pending FROM jobs WHERE id=?1",
            [id],
            |row| row.get(0),
        )
        .unwrap()
}

#[test]
fn m2_other_job_final_output_under_old_workspace_survives_root_change() {
    use hinomo_core::domain::{OutputArtifact, OutputArtifactKind};
    let root = tempfile::tempdir().unwrap();
    let final_output = std::cell::RefCell::new(PathBuf::new());
    let (original_root, old_workspace, db_path, db) =
        pending_workspace_fixture(root.path(), |old| {
            *final_output.borrow_mut() = old.join("final.mkv");
            fs::write(old.join("final.mkv"), b"final output").unwrap();
            let request = job(
                root.path(),
                "other-job",
                vec![video(Stage::Upscaling, "one", json!({"mode":"success"}))],
                None,
                false,
                0,
            );
            let output = OutputArtifact {
                kind: OutputArtifactKind::Video,
                path: old.join("final.mkv"),
            };
            (request.job, vec![output], JobState::Completed)
        });
    let final_output = final_output.into_inner();

    let report = db.reconcile_workspaces(&original_root).unwrap();
    assert!(report.cleanup_pending_jobs.contains(&"old-job".to_string()));
    assert_eq!(fs::read(&final_output).unwrap(), b"final output");
    assert_eq!(
        fs::read(old_workspace.join("checkpoint.mkv")).unwrap(),
        b"saved"
    );
    assert!(cleanup_pending(&db_path, "old-job"));
    drop(db);

    let restarted = SqliteStore::open(&db_path).unwrap();
    let report = restarted.reconcile_workspaces(&original_root).unwrap();
    assert!(report.cleanup_pending_jobs.contains(&"old-job".to_string()));
    assert!(final_output.is_file() && cleanup_pending(&db_path, "old-job"));
    drop(restarted);

    rusqlite::Connection::open(&db_path)
        .unwrap()
        .execute("UPDATE jobs SET outputs='[]' WHERE id='other-job'", [])
        .unwrap();
    let report = SqliteStore::open(&db_path)
        .unwrap()
        .reconcile_workspaces(&original_root)
        .unwrap();
    assert!(!report.cleanup_pending_jobs.contains(&"old-job".to_string()));
    assert!(!old_workspace.exists() && !cleanup_pending(&db_path, "old-job"));
}

#[test]
fn m2_unfinished_job_output_directory_under_old_workspace_blocks_cleanup() {
    let root = tempfile::tempdir().unwrap();
    let (original_root, old_workspace, db_path, db) =
        pending_workspace_fixture(root.path(), |old| {
            let mut request = job(
                root.path(),
                "other-job",
                vec![video(Stage::Upscaling, "one", json!({"mode":"success"}))],
                None,
                false,
                0,
            );
            request.job.output_directory = old.join("exports");
            (request.job, Vec::new(), JobState::Running)
        });
    let report = db.reconcile_workspaces(&original_root).unwrap();
    assert!(report.cleanup_pending_jobs.contains(&"old-job".to_string()));
    assert!(old_workspace.join("checkpoint.mkv").is_file());
    assert!(cleanup_pending(&db_path, "old-job"));
}

#[test]
fn m2_source_media_under_old_workspace_blocks_cleanup() {
    let root = tempfile::tempdir().unwrap();
    let (original_root, old_workspace, db_path, db) =
        pending_workspace_fixture(root.path(), |old| {
            let mut request = job(
                root.path(),
                "other-job",
                vec![video(Stage::Upscaling, "one", json!({"mode":"success"}))],
                None,
                false,
                0,
            );
            let path = old.join("imported-source.mp4");
            fs::write(&path, b"imported source").unwrap();
            request.job.source_media = SourceMedia::new(path).unwrap();
            (request.job, Vec::new(), JobState::Completed)
        });
    let report = db.reconcile_workspaces(&original_root).unwrap();
    assert!(report.cleanup_pending_jobs.contains(&"old-job".to_string()));
    assert_eq!(
        fs::read(old_workspace.join("imported-source.mp4")).unwrap(),
        b"imported source"
    );
    assert!(cleanup_pending(&db_path, "old-job"));
}

#[cfg(windows)]
#[tokio::test]
async fn final_major_01_locked_normal_checkpoint_preserves_completion_and_recovers() {
    use hinomo_core::domain::OutputArtifact;
    use std::os::windows::fs::OpenOptionsExt;
    let root = tempfile::tempdir().unwrap();
    let (scheduler, db, hook) = scheduler(root.path(), Arc::new(Transport::default()));
    let failed = scheduler
        .submit(failing_checkpoint_job(root.path(), "preserved-failure"))
        .wait()
        .await
        .unwrap();
    assert_eq!(failed.state, JobState::Failed);
    let failed_checkpoint = db.checkpoints("preserved-failure").unwrap().remove(0);
    let failed_bytes = fs::read(&failed_checkpoint.path).unwrap();
    let pending = scheduler.submit(job(
        root.path(),
        "locked-normal",
        vec![
            video(
                Stage::WatermarkRemoval,
                "first",
                json!({"mode":"success","copy_source":true}),
            ),
            video(
                Stage::MosaicRestoration,
                "second",
                json!({"mode":"slow_stage","duration_ms":1000,"copy_source":true}),
            ),
        ],
        None,
        false,
        0,
    ));
    let checkpoint = time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(checkpoint) = db
                .checkpoints("locked-normal")
                .unwrap()
                .into_iter()
                .find(|checkpoint| checkpoint.stage_id == "first")
            {
                break checkpoint.path;
            }
            time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let workspace = checkpoint.parent().unwrap().parent().unwrap().to_path_buf();
    let handle = fs::OpenOptions::new()
        .read(true)
        .share_mode(0x3)
        .open(&checkpoint)
        .unwrap();
    assert_eq!(
        fs::remove_file(&checkpoint).unwrap_err().raw_os_error(),
        Some(32)
    );
    let result = pending.wait().await;
    assert_eq!(
        db.job_state("locked-normal").unwrap().as_deref(),
        Some("completed")
    );
    let result =
        result.expect("completed Job must remain successful after Win32 error 32 during cleanup");
    assert_eq!(result.state, JobState::Completed);
    assert!(result.failure.is_none());
    assert_eq!(result.attempts.len(), 2);
    assert_eq!(result.outputs.len(), 1);
    assert_eq!(
        fs::read(&result.outputs[0].path).unwrap(),
        b"fixture source"
    );
    assert!(checkpoint.is_file());
    assert!(db.checkpoints("locked-normal").unwrap().is_empty());
    assert_eq!(hook.0.lock().unwrap().len(), 1);
    assert_eq!(hook.0.lock().unwrap()[0].0, "locked-normal");

    let db_path = root.path().join("jobs.db");
    let read_cleanup = || {
        rusqlite::Connection::open(&db_path)
            .unwrap()
            .query_row(
                "SELECT cleanup_pending,workspace,outputs FROM jobs WHERE id='locked-normal'",
                [],
                |row| {
                    Ok((
                        row.get::<_, bool>(0)?,
                        PathBuf::from(row.get::<_, String>(1)?),
                        row.get::<_, String>(2)?,
                    ))
                },
            )
            .unwrap()
    };
    let (cleanup_pending, stored_workspace, outputs) = read_cleanup();
    assert!(cleanup_pending);
    assert_eq!(stored_workspace, workspace);
    assert_eq!(
        serde_json::from_str::<Vec<OutputArtifact>>(&outputs).unwrap(),
        result.outputs
    );
    println!("Win32 error 32: Completed result, output and one completion hook preserved; cleanup_pending=1");
    drop(scheduler);
    drop(db);

    let reopen = || {
        Scheduler::new(
            supervisor(),
            TranslationService::new(Arc::new(Transport::default()), Duration::from_secs(2)),
            Arc::new(SqliteStore::open(&db_path).unwrap()),
            &root.path().join("normal"),
            &root.path().join("private"),
            hook.clone(),
        )
        .unwrap()
    };
    let still_locked = reopen();
    assert!(read_cleanup().0);
    assert!(checkpoint.is_file());
    assert_eq!(
        still_locked.startup_recovery().cleanup_pending_jobs,
        ["locked-normal"]
    );
    assert!(still_locked.startup_recovery().orphan_artifacts.is_empty());
    drop(still_locked);
    drop(handle);
    let restarted = reopen();
    assert!(!workspace.exists());
    assert!(!checkpoint.exists());
    assert!(!read_cleanup().0);
    assert!(restarted.startup_recovery().cleanup_pending_jobs.is_empty());
    assert!(restarted.startup_recovery().orphan_artifacts.is_empty());
    assert_eq!(hook.0.lock().unwrap().len(), 1);
    assert_eq!(fs::read(&failed_checkpoint.path).unwrap(), failed_bytes);
    let reopened_db = SqliteStore::open(&db_path).unwrap();
    assert_eq!(
        reopened_db.job_state("locked-normal").unwrap().as_deref(),
        Some("completed")
    );
    assert_eq!(
        reopened_db
            .job_state("preserved-failure")
            .unwrap()
            .as_deref(),
        Some("failed")
    );
    assert_eq!(
        reopened_db.checkpoints("preserved-failure").unwrap(),
        vec![failed_checkpoint]
    );
    assert_eq!(
        fs::read(&result.outputs[0].path).unwrap(),
        b"fixture source"
    );
    println!("restart: cleanup_pending=0, orphan_artifacts=0, hook=1, failed Checkpoint preserved");
}

#[test]
fn final_major_01_cleanup_migration_and_workspace_ownership() {
    let root = tempfile::tempdir().unwrap();
    let normal = root.path().join("normal");
    fs::create_dir(&normal).unwrap();
    let owned = normal.join(uuid::Uuid::new_v4().to_string());
    let failed = normal.join(uuid::Uuid::new_v4().to_string());
    let external = root.path().join(uuid::Uuid::new_v4().to_string());
    let nested = failed.join(uuid::Uuid::new_v4().to_string());
    let cancelled = normal.join(uuid::Uuid::new_v4().to_string());
    for path in [&owned, &external, &nested, &cancelled] {
        fs::create_dir_all(path).unwrap();
        fs::write(path.join("checkpoint.mkv"), b"saved").unwrap();
    }
    let failed_checkpoint = nested.join("checkpoint.mkv");
    let db_path = root.path().join("jobs.db");
    let db = SqliteStore::open(&db_path).unwrap();
    for (id, path, state) in [
        ("legacy-completed", &owned, JobState::Completed),
        ("legacy-cancelled", &cancelled, JobState::Cancelled),
        ("external-completed", &external, JobState::Completed),
        ("failed-owner", &failed, JobState::Failed),
        ("shared-completed", &failed, JobState::Completed),
        ("nested-completed", &nested, JobState::Completed),
    ] {
        let request = job(
            root.path(),
            id,
            vec![video(Stage::Upscaling, "one", json!({"mode":"success"}))],
            None,
            false,
            0,
        );
        db.begin(&request.job, path).unwrap();
        if state == JobState::Failed {
            rusqlite::Connection::open(&db_path)
                .unwrap()
                .execute(
                    "INSERT INTO checkpoints(job_id,stage_id,path) VALUES(?1,'one',?2)",
                    rusqlite::params![
                        id,
                        failed_checkpoint.canonicalize().unwrap().to_string_lossy()
                    ],
                )
                .unwrap();
        }
        db.finish(id, state, &[], 0).unwrap();
    }
    drop(db);
    rusqlite::Connection::open(&db_path)
        .unwrap()
        .execute("ALTER TABLE jobs DROP COLUMN cleanup_pending", [])
        .unwrap();
    let db = SqliteStore::open(&db_path).unwrap();
    let report = db.reconcile_workspaces(&normal).unwrap();
    let mut remaining = report.cleanup_pending_jobs;
    remaining.sort();
    assert_eq!(
        remaining,
        ["external-completed", "nested-completed", "shared-completed"]
    );
    assert!(!owned.exists());
    assert!(!cancelled.exists());
    assert_eq!(fs::read(external.join("checkpoint.mkv")).unwrap(), b"saved");
    assert_eq!(fs::read(&failed_checkpoint).unwrap(), b"saved");
    assert_eq!(db.checkpoints("failed-owner").unwrap().len(), 1);
    assert_eq!(
        db.job_state("failed-owner").unwrap().as_deref(),
        Some("failed")
    );
    let sql = rusqlite::Connection::open(&db_path).unwrap();
    for (id, expected) in [
        ("legacy-completed", false),
        ("legacy-cancelled", false),
        ("external-completed", true),
        ("nested-completed", true),
        ("shared-completed", true),
        ("failed-owner", false),
    ] {
        assert_eq!(
            sql.query_row(
                "SELECT cleanup_pending FROM jobs WHERE id=?1",
                [id],
                |row| row.get::<_, bool>(0)
            )
            .unwrap(),
            expected
        );
    }
    println!("legacy cleanup migration: owned completed/cancelled workspaces removed, external and failed-owned data preserved");
}

#[cfg(windows)]
#[tokio::test]
async fn final_major_01_locked_private_checkpoint_is_cleaned_after_restart() {
    use std::os::windows::fs::OpenOptionsExt;
    let root = tempfile::tempdir().unwrap();
    let (scheduler, db, _) = scheduler(root.path(), Arc::new(Transport::default()));
    let private_root = root.path().join("private");
    let mut first = video(
        Stage::WatermarkRemoval,
        "first",
        json!({"mode":"success","copy_source":true}),
    );
    first.artifact_name = "first-checkpoint.mkv".into();
    let pending = scheduler.submit(job(
        root.path(),
        "locked-private",
        vec![
            first,
            video(
                Stage::MosaicRestoration,
                "second",
                json!({"mode":"slow_stage","duration_ms":1000,"copy_source":true}),
            ),
        ],
        None,
        true,
        0,
    ));
    let (workspace, checkpoint, handle) = time::timeout(Duration::from_secs(5), async {
        'found: loop {
            for session in fs::read_dir(&private_root).unwrap().flatten() {
                if !session.file_type().unwrap().is_dir() {
                    continue;
                }
                let attempts: Vec<_> = fs::read_dir(session.path())
                    .unwrap()
                    .flatten()
                    .filter(|entry| entry.file_type().unwrap().is_dir())
                    .collect();
                if attempts.len() < 2 {
                    continue;
                }
                for attempt in attempts {
                    let path = attempt.path().join("first-checkpoint.mkv");
                    if !fs::metadata(&path)
                        .is_ok_and(|metadata| metadata.is_file() && metadata.len() > 0)
                    {
                        continue;
                    }
                    if let Ok(handle) = fs::OpenOptions::new()
                        .read(true)
                        .share_mode(0x3)
                        .open(&path)
                    {
                        break 'found (session.path(), path, handle);
                    }
                }
            }
            time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("first Private Mode checkpoint was not created");
    let result = pending.wait().await;
    assert!(
        matches!(&result, Err(hinomo_runtime::scheduler::SchedulerError::Io(error)) if error.raw_os_error() == Some(32)),
        "expected Windows sharing violation during cleanup"
    );
    assert!(checkpoint.is_file());
    assert!(
        workspace.join(".hinomo-private-session").is_file(),
        "owned-session marker was lost while checkpoint remained locked"
    );
    assert!(workspace.join(".active").is_file());
    let manager = PrivateWorkspaces::new(&private_root).unwrap();
    let blocked_orphan = manager.cleanup_orphans();
    assert!(matches!(&blocked_orphan, Err(error) if error.raw_os_error() == Some(32)));
    assert!(workspace.join(".hinomo-private-session").is_file());
    assert!(checkpoint.is_file());
    println!("locked Private Mode checkpoint: Win32 error 32, ownership marker and data retained");
    drop(handle);
    drop(scheduler);
    let restarted = configured_scheduler(
        &root.path().join("normal"),
        &private_root,
        db.clone(),
        Arc::new(ReadyGpu),
        Arc::new(Transport::default()),
        Duration::from_secs(2),
    )
    .unwrap();
    assert!(!workspace.exists());
    assert!(!checkpoint.exists());
    assert_eq!(db.job_count().unwrap(), 0);
    assert_eq!(restarted.private_jobs().unwrap(), 0);
    println!("restarted scheduler removed formerly locked workspace and checkpoint");
}

async fn http_reply(listener: tokio::net::TcpListener, response: String) {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    let (stream, _) = listener.accept().await.unwrap();
    let mut reader = BufReader::new(stream);
    let mut headers = String::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).await.unwrap();
        if line == "\r\n" || line.is_empty() {
            break;
        }
        headers.push_str(&line);
    }
    assert!(headers.starts_with("POST "));
    let length: usize = headers
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse().unwrap())
        })
        .unwrap();
    let mut body = vec![0; length];
    reader.read_exact(&mut body).await.unwrap();
    let body: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(body["model"], "fixture-model");
    reader
        .get_mut()
        .write_all(response.as_bytes())
        .await
        .unwrap();
}

async fn verify_http_redirect_policy() {
    use hinomo_runtime::translate::OpenAiTransport;
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let address = listener.local_addr().unwrap();
    let body = r#"{"choices":[{"message":{"content":"translated local"}}]}"#;
    let reply = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    let worker = tokio::spawn(http_reply(listener, reply));
    let service = TranslationService::new(
        Arc::new(
            OpenAiTransport::new(
                Arc::new(MemorySecretStore::default()),
                Duration::from_secs(2),
            )
            .unwrap(),
        ),
        Duration::from_secs(3),
    );
    let mut plan = plan(1);
    plan.local = Some(endpoint(&format!(
        "http://localhost:{}/v1/chat/completions",
        address.port()
    )));
    let chunk = plan.chunks().remove(0);
    assert_eq!(
        service
            .translate_chunk(
                "private-http",
                PrivateMode(true),
                &plan,
                TranslationLocation::Remote,
                &chunk
            )
            .await,
        Err(TranslateError::RemoteBlocked)
    );
    assert_eq!(
        service
            .translate_chunk(
                "private-http",
                PrivateMode(true),
                &plan,
                TranslationLocation::Local,
                &chunk
            )
            .await
            .unwrap(),
        hinomo_core::translation::ResponseClassification::Valid(vec!["translated local".into()])
    );
    worker.await.unwrap();
    let redirect = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let forbidden = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    plan.local = Some(endpoint(&format!(
        "http://{}/v1/chat/completions",
        redirect.local_addr().unwrap()
    )));
    let reply = format!("HTTP/1.1 307 Temporary Redirect\r\nLocation: http://{}/redirected\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",forbidden.local_addr().unwrap());
    let worker = tokio::spawn(http_reply(redirect, reply));
    assert_eq!(
        service
            .translate_chunk(
                "private-http",
                PrivateMode(true),
                &plan,
                TranslationLocation::Local,
                &chunk
            )
            .await,
        Err(TranslateError::Transport)
    );
    worker.await.unwrap();
    assert!(
        time::timeout(Duration::from_millis(100), forbidden.accept())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn m1_parallel_translation_barrier_and_fallback_fairness() {
    let root = tempfile::tempdir().unwrap();
    let transport = Arc::new(Transport {
        parallel: true,
        ..Default::default()
    });
    let (scheduler, db, hook) = scheduler(root.path(), transport.clone());
    let first = scheduler.submit(job(
        root.path(),
        "parallel",
        vec![video(
            Stage::WatermarkRemoval,
            "one",
            json!({"mode":"slow_stage","duration_ms":450}),
        )],
        Some(plan(3)),
        false,
        0,
    ));
    wait_for(|| {
        transport
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|call| call.index == 1 && call.location == TranslationLocation::Remote)
    })
    .await;
    time::sleep(Duration::from_millis(30)).await;
    let next = scheduler.submit(job(
        root.path(),
        "later",
        vec![video(
            Stage::Upscaling,
            "one",
            json!({"mode":"slow_stage","duration_ms":120}),
        )],
        None,
        false,
        99,
    ));
    wait_for(|| !db.checkpoints("parallel").unwrap().is_empty()).await;
    assert!(!first.is_finished());
    assert!(db.checkpoints("parallel").unwrap()[0].path.exists());
    assert_eq!(
        db.job_state("parallel").unwrap().as_deref(),
        Some("running")
    );
    assert!(!hook
        .0
        .lock()
        .unwrap()
        .iter()
        .any(|(id, _)| id == "parallel"));
    let first = first.wait().await.unwrap();
    let next = next.wait().await.unwrap();
    assert_eq!(first.state, JobState::Completed);
    assert_eq!(next.state, JobState::Completed);
    assert_eq!(first.untranslated_count, 0);
    let track = first.subtitle_track.unwrap();
    assert_eq!(track.language, "ko");
    assert_eq!(
        track
            .cues
            .iter()
            .map(|cue| cue.text.as_str())
            .collect::<Vec<_>>(),
        ["translated 0", "translated 1", "translated 2"]
    );
    assert_eq!(track.cues[1].range.start_ms(), 1000);
    let calls = transport.calls.lock().unwrap();
    let remote_0 = calls
        .iter()
        .find(|call| call.index == 0 && call.location == TranslationLocation::Remote)
        .unwrap();
    let remote_2 = calls
        .iter()
        .find(|call| call.index == 2 && call.location == TranslationLocation::Remote)
        .unwrap();
    let local = calls
        .iter()
        .find(|call| call.location == TranslationLocation::Local)
        .unwrap();
    let stage = &first.attempts[0];
    assert!(remote_0.started < stage.finished_at && remote_0.finished > stage.started_at);
    assert!(remote_2.finished < remote_0.finished);
    assert!(local.started >= stage.finished_at);
    assert!(next.attempts[0].started_at >= local.finished);
    assert!(
        hook.0
            .lock()
            .unwrap()
            .iter()
            .find(|(id, _)| id == "parallel")
            .unwrap()
            .1
            >= remote_0.finished
    );
    assert!(db.checkpoints("parallel").unwrap().is_empty());
}

struct ChangingGpu {
    calls: AtomicUsize,
    unavailable: Result<u64, RecoveryError>,
}
#[async_trait]
impl GpuMonitor for ChangingGpu {
    async fn available_vram_mb(&self) -> Result<u64, RecoveryError> {
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
            Ok(16384)
        } else {
            self.unavailable.clone()
        }
    }
}
struct HungMonitor;
#[async_trait]
impl GpuMonitor for HungMonitor {
    async fn available_vram_mb(&self) -> Result<u64, RecoveryError> {
        std::future::pending().await
    }
}

#[tokio::test]
async fn m1_vram_recovery_is_bounded() {
    let root = tempfile::tempdir().unwrap();
    for (unavailable, expected) in [
        (Ok(0), RecoveryError::Timeout),
        (Err(RecoveryError::QueryFailed), RecoveryError::QueryFailed),
    ] {
        let monitor = Arc::new(ChangingGpu {
            calls: AtomicUsize::new(0),
            unavailable,
        });
        let supervisor = Supervisor::new(monitor, config());
        let report = time::timeout(
            Duration::from_secs(5),
            supervisor.execute(
                attempt(root.path(), json!({"mode":"success"}), false),
                CancellationToken::new(),
            ),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(report.tree_terminated);
        assert!(matches!(
            report.disposition,
            AttemptDisposition::Completed(_)
        ));
        assert_eq!(report.available_before_mb, Some(16384));
        let next = supervisor
            .execute(
                attempt(root.path(), json!({"mode":"success"}), false),
                CancellationToken::new(),
            )
            .await;
        assert!(
            matches!(next,Err(hinomo_runtime::supervisor::SupervisorError::Gpu(ref actual)) if *actual == expected)
        );
    }
    let start = Instant::now();
    assert_eq!(
        wait_for_vram(
            &HungMonitor,
            1024,
            Duration::from_millis(60),
            Duration::from_millis(10)
        )
        .await,
        Err(RecoveryError::Timeout)
    );
    assert!(start.elapsed() < Duration::from_secs(1));
    let monitor = hinomo_runtime::supervisor::NvidiaSmi::default();
    if std::process::Command::new(&monitor.executable)
        .arg("-L")
        .output()
        .is_ok_and(|output| output.status.success())
    {
        let available = time::timeout(Duration::from_secs(3), monitor.available_vram_mb())
            .await
            .unwrap()
            .unwrap();
        println!("nvidia-smi adapter verified: {available} MiB available");
    }
}

fn failing_checkpoint_job(root: &Path, id: &str) -> JobRequest {
    job(
        root,
        id,
        vec![
            video(
                Stage::WatermarkRemoval,
                "one",
                json!({"mode":"success","copy_source":true}),
            ),
            video(
                Stage::MosaicRestoration,
                "two",
                json!({"mode":"success","copy_source":true,"fail_once_marker":root.join(format!("{id}.marker"))}),
            ),
        ],
        None,
        false,
        0,
    )
}

fn configured_scheduler(
    root: &Path,
    private_root: &Path,
    db: Arc<SqliteStore>,
    monitor: Arc<dyn GpuMonitor>,
    transport: Arc<dyn TranslationTransport>,
    timeout: Duration,
) -> Result<Scheduler, hinomo_runtime::scheduler::SchedulerError> {
    Scheduler::new(
        Supervisor::new(monitor, config()),
        TranslationService::new(transport, timeout),
        db,
        root,
        private_root,
        Arc::new(Hook::default()),
    )
}

#[tokio::test]
async fn major_m1_private_cleanup_cannot_delete_general_checkpoints() {
    let root = tempfile::tempdir().unwrap();
    let (scheduler, db, _) = scheduler(root.path(), Arc::new(Transport::default()));
    let result = scheduler
        .submit(failing_checkpoint_job(root.path(), "checkpoint-owner"))
        .wait()
        .await
        .unwrap();
    assert_eq!(result.state, JobState::Failed);
    let checkpoint = db.checkpoints("checkpoint-owner").unwrap().remove(0).path;
    assert!(checkpoint.is_file());
    drop(scheduler);
    let normal = root.path().join("normal");
    let transport = Arc::new(Transport::default());
    let rejected = configured_scheduler(
        &normal,
        &normal,
        db.clone(),
        Arc::new(ReadyGpu),
        transport.clone(),
        Duration::from_secs(2),
    );
    assert!(
        checkpoint.is_file(),
        "general Checkpoint was deleted by private orphan cleanup"
    );
    assert!(rejected.is_err(), "same roots must be rejected");
    assert!(configured_scheduler(
        &normal,
        &normal.join("child"),
        db.clone(),
        Arc::new(ReadyGpu),
        transport.clone(),
        Duration::from_secs(2)
    )
    .is_err());
    assert!(configured_scheduler(
        &normal,
        root.path(),
        db.clone(),
        Arc::new(ReadyGpu),
        transport.clone(),
        Duration::from_secs(2)
    )
    .is_err());
    let restarted = configured_scheduler(
        &normal,
        &root.path().join("private"),
        db.clone(),
        Arc::new(ReadyGpu),
        transport,
        Duration::from_secs(2),
    )
    .unwrap();
    assert!(checkpoint.is_file());
    let resumed = restarted
        .submit(failing_checkpoint_job(root.path(), "checkpoint-owner"))
        .wait()
        .await
        .unwrap();
    assert_eq!(resumed.state, JobState::Completed);
    assert_eq!(resumed.attempts.len(), 1);
    let manager = PrivateWorkspaces::new(root.path().join("private-other")).unwrap();
    let unrelated = root
        .path()
        .join("private-other")
        .join(uuid::Uuid::new_v4().to_string());
    fs::create_dir(&unrelated).unwrap();
    fs::write(unrelated.join("checkpoint.mkv"), b"preserve").unwrap();
    assert_eq!(manager.cleanup_orphans().unwrap(), 0);
    assert!(unrelated.join("checkpoint.mkv").exists());
    assert!(!unrelated.join(".active").exists());
}

#[tokio::test]
async fn major_m2_replaced_source_cannot_resume_old_checkpoint() {
    let root = tempfile::tempdir().unwrap();
    let (scheduler, db, _) = scheduler(root.path(), Arc::new(Transport::default()));
    let first = scheduler
        .submit(failing_checkpoint_job(root.path(), "changed-source"))
        .wait()
        .await
        .unwrap();
    assert_eq!(first.state, JobState::Failed);
    let checkpoint = db.checkpoints("changed-source").unwrap().remove(0).path;
    assert_eq!(fs::read(&checkpoint).unwrap(), b"fixture source");
    let database = rusqlite::Connection::open(root.path().join("jobs.db")).unwrap();
    let stored: String = database
        .query_row(
            "SELECT source_fingerprint FROM jobs WHERE id='changed-source'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        stored,
        "14:feccc439aca5debd0208adb22aa1df1ab3c43de25dac31033b9f3625f815a68e"
    );
    // Keep the byte length unchanged to require content verification.
    fs::write(root.path().join("synthetic-source.mp4"), b"changed source").unwrap();
    let resumed = scheduler
        .submit(failing_checkpoint_job(root.path(), "changed-source"))
        .wait()
        .await;
    assert!(
        matches!(
            resumed,
            Err(hinomo_runtime::scheduler::SchedulerError::Store(
                hinomo_runtime::persistence::StoreError::SourceChanged
            ))
        ),
        "resume did not reject the replaced Source Media"
    );
    assert!(checkpoint.is_file());
    assert_eq!(
        db.job_state("changed-source").unwrap().as_deref(),
        Some("failed")
    );
    assert!(!root.path().join("output-changed-source").exists());
    fs::write(root.path().join("synthetic-source.mp4"), b"fixture source").unwrap();
    database
        .execute(
            "UPDATE jobs SET source_fingerprint='' WHERE id='changed-source'",
            [],
        )
        .unwrap();
    let legacy = scheduler
        .submit(failing_checkpoint_job(root.path(), "changed-source"))
        .wait()
        .await;
    assert!(matches!(
        legacy,
        Err(hinomo_runtime::scheduler::SchedulerError::Store(
            hinomo_runtime::persistence::StoreError::SourceChanged
        ))
    ));
    assert!(checkpoint.is_file());
}

#[derive(Default)]
struct TimeoutTransport {
    dropped: Arc<AtomicUsize>,
    local_started: Mutex<Vec<Instant>>,
}
struct DropSignal(Arc<AtomicUsize>);
impl Drop for DropSignal {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}
#[async_trait]
impl TranslationTransport for TimeoutTransport {
    async fn complete(
        &self,
        request: TranslationRequest<'_>,
    ) -> Result<TranslationResponse, TranslateError> {
        if request.endpoint.location() == TranslationLocation::Remote {
            return Err(TranslateError::Transport);
        }
        self.local_started.lock().unwrap().push(Instant::now());
        let _signal = DropSignal(self.dropped.clone());
        std::future::pending().await
    }
}

struct AdjustableGpu {
    free: AtomicUsize,
    calls: AtomicUsize,
}
#[async_trait]
impl GpuMonitor for AdjustableGpu {
    async fn available_vram_mb(&self) -> Result<u64, RecoveryError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(self.free.load(Ordering::SeqCst) as u64)
    }
}

#[tokio::test]
async fn major_m3_local_timeout_resume_recovers_gpu() {
    let root = tempfile::tempdir().unwrap();
    let db = Arc::new(SqliteStore::open(&root.path().join("normal.db")).unwrap());
    let transport = Arc::new(TimeoutTransport::default());
    let dropped = transport.dropped.clone();
    let monitor = Arc::new(AdjustableGpu {
        free: AtomicUsize::new(16384),
        calls: AtomicUsize::new(0),
    });
    let scheduler = configured_scheduler(
        &root.path().join("normal"),
        &root.path().join("private"),
        db,
        monitor.clone(),
        transport.clone(),
        Duration::from_millis(40),
    )
    .unwrap();
    let result = scheduler
        .submit(job(
            root.path(),
            "local-timeout",
            Vec::new(),
            Some(plan(1)),
            false,
            0,
        ))
        .wait()
        .await
        .unwrap();
    assert_eq!(result.state, JobState::Completed);
    assert_eq!(result.untranslated_warning(), Some(1));
    assert_eq!(result.subtitle_track.unwrap().cues[0].text, "original 0");
    assert_eq!(dropped.load(Ordering::SeqCst), 1);
    let calls_before = monitor.calls.load(Ordering::SeqCst);
    let blocked = scheduler
        .submit(job(
            root.path(),
            "before-resume",
            vec![video(Stage::Upscaling, "one", json!({"mode":"success"}))],
            None,
            false,
            0,
        ))
        .wait()
        .await
        .unwrap();
    assert_eq!(blocked.state, JobState::Failed);
    assert!(blocked.attempts.is_empty());
    assert_eq!(monitor.calls.load(Ordering::SeqCst), calls_before);
    monitor.free.store(0, Ordering::SeqCst);
    scheduler.resume();
    let unavailable = scheduler
        .submit(job(
            root.path(),
            "unavailable-after-resume",
            vec![video(Stage::Upscaling, "one", json!({"mode":"success"}))],
            None,
            false,
            0,
        ))
        .wait()
        .await
        .unwrap();
    assert_eq!(unavailable.state, JobState::Failed);
    assert!(unavailable.attempts.is_empty());
    assert!(monitor.calls.load(Ordering::SeqCst) > calls_before);
    monitor.free.store(16384, Ordering::SeqCst);
    scheduler.resume();
    let next = scheduler
        .submit(job(
            root.path(),
            "after-timeout",
            vec![video(Stage::Upscaling, "one", json!({"mode":"success"}))],
            None,
            false,
            0,
        ))
        .wait()
        .await
        .unwrap();
    assert_eq!(
        next.state,
        JobState::Completed,
        "GPU queue remained permanently blocked after local timeout"
    );
    assert_eq!(next.attempts[0].available_before_mb, Some(16384));
    assert_combined_video_timeout(&scheduler, root.path(), &transport).await;
}

async fn assert_combined_video_timeout(
    scheduler: &Scheduler,
    root: &Path,
    transport: &TimeoutTransport,
) {
    let drops_before = transport.dropped.load(Ordering::SeqCst);
    let calls_before = transport.local_started.lock().unwrap().len();
    let combined = scheduler
        .submit(job(
            root,
            "combined-video-timeout",
            vec![
                video(
                    Stage::WatermarkRemoval,
                    "first",
                    json!({"mode":"slow_stage","duration_ms":250}),
                ),
                video(
                    Stage::MosaicRestoration,
                    "second",
                    json!({"mode":"slow_stage","duration_ms":100}),
                ),
            ],
            Some(plan(1)),
            false,
            0,
        ))
        .wait()
        .await
        .unwrap();
    assert_eq!(
        combined.state,
        JobState::Completed,
        "local timeout interrupted the same Job's video branch"
    );
    assert_eq!(combined.attempts.len(), 2);
    assert!(combined
        .attempts
        .iter()
        .all(|attempt| matches!(attempt.disposition, AttemptDisposition::Completed(_))));
    assert_eq!(combined.outputs.len(), 2);
    let video_output = combined
        .outputs
        .iter()
        .find(|output| output.kind == hinomo_core::domain::OutputArtifactKind::Video)
        .unwrap();
    assert_eq!(
        fs::read(&video_output.path).unwrap(),
        b"hinomo mock artifact\n"
    );
    assert_eq!(combined.untranslated_warning(), Some(1));
    assert_eq!(combined.subtitle_track.unwrap().cues[0].text, "original 0");
    assert_eq!(transport.dropped.load(Ordering::SeqCst), drops_before + 1);
    let local_started = transport.local_started.lock().unwrap()[calls_before];
    assert!(
        local_started >= combined.attempts[1].finished_at,
        "local translation acquired GPU before both video Stages finished"
    );
    scheduler.resume();
    let following = scheduler
        .submit(job(
            root,
            "after-combined-timeout",
            vec![video(Stage::Upscaling, "one", json!({"mode":"success"}))],
            None,
            false,
            0,
        ))
        .wait()
        .await
        .unwrap();
    assert_eq!(following.state, JobState::Completed);
    assert_eq!(following.attempts[0].available_before_mb, Some(16384));
}

#[tokio::test]
async fn final_major_m1_managed_roots_reject_source_and_output_collisions() {
    let root = tempfile::tempdir().unwrap();
    let (scheduler, db, _) = scheduler(root.path(), Arc::new(Transport::default()));
    let first = scheduler
        .submit(failing_checkpoint_job(root.path(), "preserved-a"))
        .wait()
        .await
        .unwrap();
    assert_eq!(first.state, JobState::Failed);
    let checkpoint = db.checkpoints("preserved-a").unwrap().remove(0).path;
    let original = fs::read(&checkpoint).unwrap();
    let a_workspace = checkpoint.parent().unwrap().parent().unwrap();
    let normal = root.path().join("normal");
    let private = root.path().join("private");
    let mut colliding = job(
        root.path(),
        "colliding-b",
        vec![video(Stage::Upscaling, "one", json!({"mode":"success"}))],
        None,
        false,
        0,
    );
    colliding.job.output_directory = a_workspace
        .join("not-created")
        .join("..")
        .join("foreign-output");
    let rejected = scheduler.submit(colliding).wait().await;
    assert!(
        matches!(
            rejected,
            Err(hinomo_runtime::scheduler::SchedulerError::InvalidJob)
        ),
        "another Job's managed Checkpoint directory was accepted as output"
    );
    assert_eq!(fs::read(&checkpoint).unwrap(), original);
    assert!(!a_workspace.join("foreign-output").exists());
    assert!(db.job_state("colliding-b").unwrap().is_none());
    for (index, output) in [
        normal.clone(),
        root.path().to_path_buf(),
        private.join("new").join("nested"),
    ]
    .into_iter()
    .enumerate()
    {
        let mut invalid = job(
            root.path(),
            &format!("invalid-output-{index}"),
            vec![video(Stage::Upscaling, "one", json!({"mode":"success"}))],
            None,
            false,
            0,
        );
        invalid.job.output_directory = output;
        assert!(matches!(
            scheduler.submit(invalid).wait().await,
            Err(hinomo_runtime::scheduler::SchedulerError::InvalidJob)
        ));
    }
    let mut invalid_source = job(
        root.path(),
        "invalid-source",
        vec![video(Stage::Upscaling, "one", json!({"mode":"success"}))],
        None,
        false,
        0,
    );
    invalid_source.job.source_media = SourceMedia::new(&checkpoint).unwrap();
    assert!(matches!(
        scheduler.submit(invalid_source).wait().await,
        Err(hinomo_runtime::scheduler::SchedulerError::InvalidJob)
    ));
    for (index, path) in [
        root.path().to_path_buf(),
        private.join("not-created").join("source.mp4"),
    ]
    .into_iter()
    .enumerate()
    {
        let mut invalid = job(
            root.path(),
            &format!("invalid-source-{index}"),
            vec![video(Stage::Upscaling, "one", json!({"mode":"success"}))],
            None,
            false,
            0,
        );
        invalid.job.source_media = SourceMedia::new(path).unwrap();
        assert!(matches!(
            scheduler.submit(invalid).wait().await,
            Err(hinomo_runtime::scheduler::SchedulerError::InvalidJob)
        ));
    }
    #[cfg(windows)]
    let aliases = {
        let junction = root.path().join("managed-junction");
        let output = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", "New-Item -ItemType Junction -Path $env:HINOMO_FIXTURE_ALIAS -Target $env:HINOMO_FIXTURE_TARGET -ErrorAction Stop | Out-Null"])
        .env("HINOMO_FIXTURE_ALIAS", &junction).env("HINOMO_FIXTURE_TARGET", &normal).output().expect("failed to launch junction creation");
        assert!(
            output.status.success(),
            "junction creation failed: {}",
            output.status
        );
        let mut aliases = vec![("junction", junction)];
        let symlink = root.path().join("managed-symlink");
        if std::os::windows::fs::symlink_dir(&normal, &symlink).is_ok() {
            aliases.push(("symlink", symlink));
        }
        aliases
    };
    #[cfg(unix)]
    let aliases = {
        let symlink = root.path().join("managed-symlink");
        std::os::unix::fs::symlink(&normal, &symlink).unwrap();
        [("symlink", symlink)]
    };
    for (kind, alias) in aliases {
        let mut aliased = job(
            root.path(),
            "aliased-output",
            vec![video(Stage::Upscaling, "one", json!({"mode":"success"}))],
            None,
            false,
            0,
        );
        aliased.job.output_directory = alias.join("uncreated-output");
        assert!(matches!(
            scheduler.submit(aliased).wait().await,
            Err(hinomo_runtime::scheduler::SchedulerError::InvalidJob)
        ));
        assert!(!normal.join("uncreated-output").exists());
        let mut aliased_source = job(
            root.path(),
            "aliased-source",
            vec![video(Stage::Upscaling, "one", json!({"mode":"success"}))],
            None,
            false,
            0,
        );
        let relative = checkpoint
            .strip_prefix(normal.canonicalize().unwrap())
            .unwrap();
        aliased_source.job.source_media = SourceMedia::new(alias.join(relative)).unwrap();
        assert!(matches!(
            scheduler.submit(aliased_source).wait().await,
            Err(hinomo_runtime::scheduler::SchedulerError::InvalidJob)
        ));
        #[cfg(windows)]
        fs::remove_dir(&alias).unwrap();
        #[cfg(unix)]
        fs::remove_file(&alias).unwrap();
        println!("managed-root {kind} rejected");
    }
    assert_eq!(fs::read(&checkpoint).unwrap(), original);
    let resumed = scheduler
        .submit(failing_checkpoint_job(root.path(), "preserved-a"))
        .wait()
        .await
        .unwrap();
    assert_eq!(resumed.state, JobState::Completed);
    assert_eq!(resumed.attempts.len(), 1);
    assert_eq!(fs::read(&resumed.outputs[0].path).unwrap(), original);
}

#[tokio::test]
async fn final_major_m2_video_branch_finishes_before_local_timeout() {
    let root = tempfile::tempdir().unwrap();
    let db = Arc::new(SqliteStore::open(&root.path().join("normal.db")).unwrap());
    let transport = Arc::new(TimeoutTransport::default());
    let scheduler = configured_scheduler(
        &root.path().join("normal"),
        &root.path().join("private"),
        db,
        Arc::new(ReadyGpu),
        transport.clone(),
        Duration::from_millis(40),
    )
    .unwrap();
    assert_combined_video_timeout(&scheduler, root.path(), &transport).await;
}

#[tokio::test]
async fn final_major_m3_catalog_gpu_minimum_cannot_be_bypassed() {
    let root = tempfile::tempdir().unwrap();
    let db = Arc::new(SqliteStore::open(&root.path().join("normal.db")).unwrap());
    let monitor = Arc::new(AdjustableGpu {
        free: AtomicUsize::new(512),
        calls: AtomicUsize::new(0),
    });
    let scheduler = configured_scheduler(
        &root.path().join("normal"),
        &root.path().join("private"),
        db.clone(),
        monitor.clone(),
        Arc::new(Transport::default()),
        Duration::from_secs(2),
    )
    .unwrap();
    let mut stage = video(Stage::Upscaling, "seed", json!({"mode":"success"}));
    stage.engine_id = "upscale-seedvr2-3b".into();
    stage.required_vram_mb = 0;
    let result = scheduler
        .submit(job(
            root.path(),
            "catalog-low",
            vec![stage.clone()],
            None,
            false,
            0,
        ))
        .wait()
        .await
        .unwrap();
    assert_eq!(
        result.state,
        JobState::Failed,
        "registered Engine bypassed its catalog minimum"
    );
    assert!(result.attempts.is_empty());
    assert!(monitor.calls.load(Ordering::SeqCst) > 0);
    assert_eq!(
        db.job_state("catalog-low").unwrap().as_deref(),
        Some("failed")
    );
    let mut raw = attempt(root.path(), json!({"mode":"success"}), false);
    raw.spec.engine_id = stage.engine_id.clone();
    raw.required_vram_mb = 0;
    let result = Supervisor::new(monitor.clone(), config())
        .execute(raw, CancellationToken::new())
        .await;
    assert!(matches!(
        result,
        Err(hinomo_runtime::supervisor::SupervisorError::Gpu(
            RecoveryError::Timeout
        ))
    ));
    monitor.free.store(8192, Ordering::SeqCst);
    let success = scheduler
        .submit(job(
            root.path(),
            "catalog-ready",
            vec![stage.clone()],
            None,
            false,
            0,
        ))
        .wait()
        .await
        .unwrap();
    assert_eq!(success.state, JobState::Completed);
    assert_eq!(success.attempts[0].available_before_mb, Some(8192));
    stage.required_vram_mb = 12000;
    let stricter = scheduler
        .submit(job(
            root.path(),
            "catalog-stricter",
            vec![stage.clone()],
            None,
            false,
            0,
        ))
        .wait()
        .await
        .unwrap();
    assert_eq!(stricter.state, JobState::Failed);
    assert!(stricter.attempts.is_empty());
    let calls = monitor.calls.load(Ordering::SeqCst);
    stage.stage = Stage::WatermarkRemoval;
    assert!(matches!(
        scheduler
            .submit(job(
                root.path(),
                "catalog-mismatch",
                vec![stage],
                None,
                false,
                0
            ))
            .wait()
            .await,
        Err(hinomo_runtime::scheduler::SchedulerError::InvalidJob)
    ));
    assert_eq!(monitor.calls.load(Ordering::SeqCst), calls);
}

#[tokio::test]
async fn major_m4_completed_last_stage_does_not_require_next_gpu_query() {
    let root = tempfile::tempdir().unwrap();
    let db = Arc::new(SqliteStore::open(&root.path().join("normal.db")).unwrap());
    let monitor = Arc::new(ChangingGpu {
        calls: AtomicUsize::new(0),
        unavailable: Err(RecoveryError::QueryFailed),
    });
    let scheduler = configured_scheduler(
        &root.path().join("normal"),
        &root.path().join("private"),
        db.clone(),
        monitor.clone(),
        Arc::new(Transport::default()),
        Duration::from_secs(2),
    )
    .unwrap();
    let result = scheduler
        .submit(job(
            root.path(),
            "last-stage",
            vec![video(Stage::Upscaling, "one", json!({"mode":"success"}))],
            None,
            false,
            0,
        ))
        .wait()
        .await
        .unwrap();
    assert!(matches!(
        result.attempts[0].disposition,
        AttemptDisposition::Completed(_)
    ));
    assert_eq!(
        result.state,
        JobState::Completed,
        "successful last Stage was lost due to a later VRAM query"
    );
    assert_eq!(result.outputs.len(), 1);
    assert!(result.outputs[0].path.is_file());
    assert_eq!(monitor.calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        db.job_state("last-stage").unwrap().as_deref(),
        Some("completed")
    );
    drop(scheduler);
    let monitor = Arc::new(ChangingGpu {
        calls: AtomicUsize::new(0),
        unavailable: Ok(512),
    });
    let scheduler = configured_scheduler(
        &root.path().join("normal"),
        &root.path().join("private"),
        db,
        monitor.clone(),
        Arc::new(Transport::default()),
        Duration::from_secs(2),
    )
    .unwrap();
    let first = video(Stage::WatermarkRemoval, "first", json!({"mode":"success"}));
    let mut second = video(Stage::Upscaling, "second", json!({"mode":"success"}));
    second.required_vram_mb = 512;
    let result = scheduler
        .submit(job(
            root.path(),
            "lower-next-demand",
            vec![first, second],
            None,
            false,
            0,
        ))
        .wait()
        .await
        .unwrap();
    assert_eq!(result.state, JobState::Completed);
    assert_eq!(
        result
            .attempts
            .iter()
            .map(|attempt| attempt.available_before_mb)
            .collect::<Vec<_>>(),
        [Some(16384), Some(512)]
    );
    assert_eq!(monitor.calls.load(Ordering::SeqCst), 2);
    drop(scheduler);
    let db = Arc::new(SqliteStore::open(&root.path().join("third.db")).unwrap());
    let monitor = Arc::new(ChangingGpu {
        calls: AtomicUsize::new(0),
        unavailable: Ok(512),
    });
    let transport = Arc::new(Transport {
        fail_all: true,
        ..Default::default()
    });
    let scheduler = configured_scheduler(
        &root.path().join("third-normal"),
        &root.path().join("third-private"),
        db,
        monitor.clone(),
        transport.clone(),
        Duration::from_secs(2),
    )
    .unwrap();
    let mut translation = plan(1);
    translation.local_required_vram_mb = 512;
    let result = scheduler
        .submit(job(
            root.path(),
            "lower-local-demand",
            vec![video(
                Stage::WatermarkRemoval,
                "one",
                json!({"mode":"slow_stage","duration_ms":150}),
            )],
            Some(translation),
            false,
            0,
        ))
        .wait()
        .await
        .unwrap();
    assert_eq!(result.state, JobState::Completed);
    assert_eq!(monitor.calls.load(Ordering::SeqCst), 2);
    assert!(transport
        .calls
        .lock()
        .unwrap()
        .iter()
        .any(|call| call.location == TranslationLocation::Local));
}

#[tokio::test]
async fn major_m5_missing_oom_params_not_retried_without_reduction() {
    let root = tempfile::tempdir().unwrap();
    let (scheduler, _, _) = scheduler(root.path(), Arc::new(Transport::default()));
    let no_defaults = scheduler
        .submit(job(
            root.path(),
            "no-backoff",
            vec![video(
                Stage::WatermarkRemoval,
                "one",
                json!({"mode":"oom_once"}),
            )],
            None,
            false,
            0,
        ))
        .wait()
        .await
        .unwrap();
    assert_eq!(
        no_defaults.state,
        JobState::Failed,
        "all-None backoff incorrectly succeeded"
    );
    assert_eq!(no_defaults.attempts.len(), 1);
    let mut seed = video(
        Stage::Upscaling,
        "one",
        json!({"mode":"oom_once","expected_backoff":{"vae_encode_tile_size":256,"vae_decode_tile_size":256,"batch_size":1}}),
    );
    seed.engine_id = "upscale-seedvr2-3b".into();
    let from_defaults = scheduler
        .submit(job(
            root.path(),
            "catalog-backoff",
            vec![seed],
            None,
            false,
            0,
        ))
        .wait()
        .await
        .unwrap();
    assert_eq!(from_defaults.state, JobState::Completed);
    assert_eq!(from_defaults.attempts.len(), 2);
    assert!(from_defaults.attempts[0].oom_backoff.is_none());
    let changes: Vec<_> = from_defaults.oom_backoffs().collect();
    assert_eq!(changes.len(), 1);
    assert_eq!(
        (
            changes[0].before.vae_encode_tile_size,
            changes[0].after.vae_encode_tile_size
        ),
        (Some(512), Some(256))
    );
    assert_eq!(
        (
            changes[0].before.vae_decode_tile_size,
            changes[0].after.vae_decode_tile_size
        ),
        (Some(512), Some(256))
    );
    assert_eq!(
        (changes[0].before.batch_size, changes[0].after.batch_size),
        (Some(5), Some(1))
    );
    println!("catalog OOM delta: {:?}", changes[0]);
    let mut invalid = attempt(
        root.path(),
        json!({"mode":"oom_once","backoff":{"before":{},"after":{}}}),
        false,
    );
    invalid.spec.attempt = NonZeroU32::new(2).unwrap();
    let rejected = supervisor()
        .execute(invalid, CancellationToken::new())
        .await
        .unwrap();
    assert!(matches!(
        rejected.disposition,
        AttemptDisposition::Failed {
            code: EngineErrorCode::InvalidInput,
            ..
        }
    ));
    for invalid_value in [json!(true), json!(1.0)] {
        let mut invalid = attempt(
            root.path(),
            json!({"mode":"oom_once","tile_size":invalid_value,"backoff":{"before":{"tile_size":2},"after":{"tile_size":1}}}),
            false,
        );
        invalid.spec.attempt = NonZeroU32::new(2).unwrap();
        let rejected = supervisor()
            .execute(invalid, CancellationToken::new())
            .await
            .unwrap();
        assert!(matches!(
            rejected.disposition,
            AttemptDisposition::Failed {
                code: EngineErrorCode::InvalidInput,
                ..
            }
        ));
    }
}

#[tokio::test]
async fn major_m6_remote_requires_https_and_length_not_accepted() {
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let url = format!(
        "http://{}/v1/chat/completions",
        listener.local_addr().unwrap()
    );
    let body = r#"{"choices":[{"finish_reason":"length","message":{"content":"truncated"}}]}"#;
    let worker = tokio::spawn(http_reply(listener,format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len())));
    let service = TranslationService::new(
        Arc::new(
            hinomo_runtime::translate::OpenAiTransport::new(
                Arc::new(MemorySecretStore::default()),
                Duration::from_secs(2),
            )
            .unwrap(),
        ),
        Duration::from_secs(3),
    );
    let mut plan = plan(1);
    plan.local = Some(endpoint(&url));
    let result = service
        .translate_chunk(
            "length",
            PrivateMode(true),
            &plan,
            TranslationLocation::Local,
            &plan.chunks().remove(0),
        )
        .await;
    worker.await.unwrap();
    assert_eq!(
        result,
        Err(TranslateError::Truncated),
        "truncated translation was accepted"
    );
    assert!(TranslationEndpoint::new(
        "http://translation.invalid/v1/chat/completions",
        "model",
        None
    )
    .is_err());
    assert!(
        TranslationEndpoint::new("http://127.0.0.1:8080/v1/chat/completions", "model", None)
            .is_ok()
    );
    assert!(TranslationEndpoint::new(
        "https://translation.invalid/v1/chat/completions",
        "model",
        None
    )
    .is_ok());
}
