mod disk;
mod gpu;
mod publish;
mod subtitle;
mod types;

use gpu::{GpuGate, Registration, Turn};
use publish::{
    effective_subtitle_lang, publish_outputs, subtitle_output_stem, write_configured_subtitles,
    write_srt_file_new,
};
use subtitle::apply_translation;
pub use types::{
    CompletionHook, FinalEncodeConfig, JobHandle, JobProgressUpdate, JobRequest, JobResult,
    NoCompletionHook, SchedulerError, SttStageSpec, SubmitOptions, SubtitleTranslationConfig,
    VideoStage,
};

use crate::{
    catalog::EngineCatalog,
    persistence::{MemoryStore, RecoveryReport, SqliteStore, StoreError, StoredStagePlan},
    pipeline::{
        video_output, PipelineError, PreviewSampleRequest, PreviewSampleResult,
        PreviewStagesRequest, VideoStageSpec, CHECKPOINT_PARAM,
    },
    privacy::{OutputContract, PrivateWorkspaces, RecoveryMeta, RecoverySession, RecoveryStage},
    supervisor::{
        check_slot, ArtifactValidation, AttemptDisposition, AttemptReport, AttemptRequest,
        EngineCommand, Supervisor, ValidatedArtifact,
    },
    translate::{OwnedChunk, TranslationPlan, TranslationService},
};
use hinomo_core::{
    domain::{
        BatchConstraint, CheckpointMode, Job, OomBackoffPolicy, OomDecision, OomParameters,
        OutputArtifact, OutputArtifactKind, SourceMedia, Stage, SubtitleOutputOptions,
        SubtitleTrack, TranslationLocation,
    },
    ipc::{EngineErrorCode, EventBody, IpcEvent, RunSpec},
    job::{JobBranch, JobState, JobStateMachine},
    translation::{parse_stt_track_json, ResponseClassification, TranslationDecision},
};
use hinomo_media::{ArtifactExpectation, MediaTools, NvencCodec};
use serde_json::{Map, Value};
use std::{
    collections::{BTreeMap, HashSet},
    ffi::OsString,
    fs, io,
    num::NonZeroU32,
    path::{Component, Path, PathBuf},
    process::Stdio,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};
use tokio::{
    io::AsyncBufReadExt,
    sync::{broadcast, mpsc},
    task::{JoinHandle, JoinSet},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[derive(Clone)]
pub struct Scheduler {
    inner: Arc<SchedulerInner>,
}
struct SchedulerInner {
    supervisor: Supervisor,
    translation: TranslationService,
    sqlite: Arc<SqliteStore>,
    memory: MemoryStore,
    work_root: PathBuf,
    private: PrivateWorkspaces,
    gpu: Arc<GpuGate>,
    hook: Arc<dyn CompletionHook>,
    recovery: RecoveryReport,
    catalog: EngineCatalog,
    active_jobs: Mutex<HashSet<String>>,
    _lock: fs::File,
}

struct ActiveJobGuard {
    inner: Arc<SchedulerInner>,
    job_id: String,
}

impl Drop for ActiveJobGuard {
    fn drop(&mut self) {
        if let Ok(mut active) = self.inner.active_jobs.lock() {
            active.remove(&self.job_id);
        }
    }
}

impl SchedulerInner {
    fn try_claim_job(self: &Arc<Self>, job_id: &str) -> Result<ActiveJobGuard, SchedulerError> {
        if job_id.is_empty() {
            return Err(SchedulerError::InvalidJob);
        }
        let mut active = self.active_jobs.lock().map_err(|_| SchedulerError::State)?;
        if !active.insert(job_id.to_owned()) {
            return Err(SchedulerError::JobAlreadyActive);
        }
        Ok(ActiveJobGuard {
            inner: self.clone(),
            job_id: job_id.to_owned(),
        })
    }
}

impl Scheduler {
    pub fn new(
        supervisor: Supervisor,
        translation: TranslationService,
        sqlite: Arc<SqliteStore>,
        work_root: &Path,
        private_root: &Path,
        hook: Arc<dyn CompletionHook>,
    ) -> Result<Self, SchedulerError> {
        fs::create_dir_all(work_root)?;
        let work_root = work_root.canonicalize()?;
        let mut private = PrivateWorkspaces::new(private_root)?;
        private.media_tools = supervisor.media_tools.clone();
        if workspace_roots_overlap(&work_root, private.root()) {
            return Err(SchedulerError::OverlappingWorkspaces);
        }
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(work_root.join(".scheduler-lock"))?;
        fs2::FileExt::try_lock_exclusive(&lock)?;
        private.cleanup_orphans()?;
        let recovery = sqlite.reconcile_workspaces(&work_root)?;
        let catalog = EngineCatalog::builtin().map_err(|_| SchedulerError::InvalidJob)?;
        Ok(Self {
            inner: Arc::new(SchedulerInner {
                supervisor: supervisor.for_scheduler(),
                translation,
                sqlite,
                memory: MemoryStore::default(),
                work_root,
                private,
                gpu: Arc::new(GpuGate::default()),
                hook,
                recovery,
                catalog,
                active_jobs: Mutex::new(HashSet::new()),
                _lock: lock,
            }),
        })
    }

    pub fn pause(&self) {
        self.inner.gpu.set_paused(true);
    }
    /// After a local HTTP timeout, the caller confirms the provider has stopped inference.
    /// The next GPU operation must still pass its own VRAM check before execution.
    pub fn resume(&self) {
        self.inner.gpu.resume();
    }
    pub fn media_tools(&self) -> MediaTools {
        self.inner.supervisor.media_tools.get()
    }

    pub fn set_media_tools(&self, tools: MediaTools) {
        self.inner.supervisor.media_tools.set(tools);
    }

    pub fn private_workspaces(&self) -> PrivateWorkspaces {
        self.inner.private.clone()
    }

    pub fn private_jobs(&self) -> Result<usize, StoreError> {
        self.inner.memory.job_count()
    }

    pub fn startup_recovery(&self) -> &RecoveryReport {
        &self.inner.recovery
    }

    pub fn submit(&self, request: JobRequest) -> JobHandle {
        self.submit_with_options(request, SubmitOptions::default())
    }

    pub fn submit_with_options(&self, request: JobRequest, options: SubmitOptions) -> JobHandle {
        let claim = self.inner.try_claim_job(&request.job.id);
        match claim {
            Ok(guard) => self.submit_claimed(request, options, guard, None),
            Err(error) => {
                let cancel = CancellationToken::new();
                let worker = tokio::spawn(async move { Err(error) });
                JobHandle { cancel, worker }
            }
        }
    }

    pub fn submit_restored(
        &self,
        job_id: String,
        output_directory: &Path,
        session: RecoverySession,
        options: SubmitOptions,
    ) -> Result<JobHandle, SchedulerError> {
        self.inner.gpu.check_tree()?;
        let guard = self.inner.try_claim_job(&job_id)?;
        let checkpoint = session
            .inspect()?
            .checkpoint
            .ok_or(SchedulerError::NotResumable)?;
        let RecoveryStage::Restored(path) = checkpoint.stage else {
            return Err(SchedulerError::NotResumable);
        };
        let video = ValidatedArtifact::from_existing(session.path(), &path)?;
        let source = self.inner.validate_job_path(&checkpoint.source)?;
        let directory = self.inner.validate_job_path(output_directory)?;
        disk::preflight(session.path(), &directory, true)?;
        let directory = self.inner.prepare_output_directory(&directory)?;
        if checkpoint.blocked.is_some() {
            return Err(SchedulerError::NotResumable);
        }
        let contract = checkpoint.contract;
        let subtitles: SubtitleResult = if contract.has_subtitle_pipeline {
            let name = contract
                .completed_subtitles
                .ok_or(SchedulerError::NotResumable)?;
            let file =
                ValidatedArtifact::from_existing(session.path(), &session.path().join(name))?;
            let tracks: SubtitleResult = serde_json::from_reader(fs::File::open(file.path())?)
                .map_err(|_| SchedulerError::NotResumable)?;
            if tracks.track.is_none() {
                return Err(SchedulerError::NotResumable);
            }
            tracks
        } else {
            SubtitleResult::default()
        };
        let mut encode = options.final_encode.ok_or(SchedulerError::InvalidJob)?;
        encode.codec = contract.final_codec;
        let inner = self.inner.clone();
        let cancel = CancellationToken::new();
        let token = cancel.clone();
        let turn = inner.gpu.job_turn(0);
        let report = EncodeProgress::new(options.progress, &job_id, encode.codec, true);
        let worker = tokio::spawn(async move {
            let _guard = guard;
            let result = async {
                let streams =
                    source_streams(&encode.media_tools, &source, checkpoint.clip_range, &token)
                        .await?;
                let slot = check_slot(&token).await;
                let verified = video
                    .verify_video(
                        &encode.media_tools,
                        &ArtifactExpectation {
                            duration_ms: Some(streams.duration_ms),
                            ..Default::default()
                        },
                        std::time::Duration::from_secs(5),
                        &token,
                    )
                    .await;
                drop(slot);
                if token.is_cancelled() {
                    return Err(SchedulerError::Cancelled);
                }
                verified?;
                let lease = inner
                    .gpu
                    .acquire_encoder(&inner.supervisor, inner.gpu.reserve(turn), &token)
                    .await?;
                publish_encoded_outputs(
                    lease,
                    &directory,
                    session.path(),
                    &video,
                    contract.final_video_engine_id.as_deref(),
                    &source,
                    &subtitle_output_stem(&source, true),
                    checkpoint.clip_range,
                    Some(streams),
                    checkpoint.has_audio,
                    true,
                    &encode,
                    subtitles.original_track.as_ref(),
                    subtitles.track.as_ref(),
                    contract.subtitle_options.as_ref(),
                    &report,
                    &token,
                )
                .await
            }
            .await;
            let (state, outputs, failure) = match result {
                Ok(outputs) => {
                    session.discard()?;
                    inner.hook.completed(&job_id);
                    (JobState::Completed, outputs, None)
                }
                Err(SchedulerError::Cancelled) => {
                    session.discard()?;
                    (JobState::Cancelled, Vec::new(), None)
                }
                Err(e) => (JobState::Failed, Vec::new(), Some(e.to_string())),
            };
            Ok(JobResult {
                job_id,
                state,
                outputs,
                failure,
                subtitle_track: subtitles.track,
                untranslated_count: subtitles.untranslated,
                attempts: Vec::new(),
            })
        });
        Ok(JobHandle { cancel, worker })
    }

    pub fn submit_recovery(
        &self,
        request: JobRequest,
        options: SubmitOptions,
        session: RecoverySession,
    ) -> Result<JobHandle, SchedulerError> {
        if !request.job.private_mode.0
            || options.final_encode.is_none()
            || request.stages.len() != 1
            || request.stages[0].engine_id != crate::pipeline::MOSAIC_KUKKIRI_LTX_ENGINE_ID
        {
            return Err(SchedulerError::InvalidJob);
        }
        let guard = self.inner.try_claim_job(&request.job.id)?;
        Ok(self.submit_claimed(request, options, guard, Some(session)))
    }

    fn submit_claimed(
        &self,
        request: JobRequest,
        options: SubmitOptions,
        guard: ActiveJobGuard,
        recovery: Option<RecoverySession>,
    ) -> JobHandle {
        let cancel = CancellationToken::new();
        let inner = self.inner.clone();
        let token = cancel.clone();
        let turn = inner.gpu.job_turn(request.priority);
        let worker = tokio::spawn(async move {
            let _active_guard = guard;
            let result = inner
                .run(request, options, turn, token, recovery.as_ref())
                .await?;
            if matches!(result.state, JobState::Completed | JobState::Cancelled) {
                if let Some(session) = recovery {
                    session.discard()?;
                }
            }
            Ok(result)
        });
        JobHandle { cancel, worker }
    }

    pub fn resume_job(
        &self,
        job_id: &str,
        options: SubmitOptions,
    ) -> Result<JobHandle, SchedulerError> {
        self.resume_job_with_env(job_id, options, &BTreeMap::new())
    }

    pub fn resume_job_with_env(
        &self,
        job_id: &str,
        options: SubmitOptions,
        engine_env: &BTreeMap<OsString, OsString>,
    ) -> Result<JobHandle, SchedulerError> {
        let guard = self.inner.try_claim_job(job_id)?;
        let stored = self
            .inner
            .sqlite
            .load_resumable_job(job_id)
            .map_err(|_| SchedulerError::NotResumable)?;
        let stages = stored
            .stages
            .into_iter()
            .map(|stage| {
                let batch_constraint = if stage.backoff == "FourNPlusOne" {
                    BatchConstraint::FourNPlusOne
                } else {
                    BatchConstraint::Any
                };
                let backoff = OomBackoffPolicy {
                    batch_constraint,
                    min_tile_size: stage.min_tile_size.unwrap_or(1).max(1),
                    ..OomBackoffPolicy::for_engine(&stage.engine_id)
                };
                VideoStage {
                    stage: stage.stage,
                    stage_id: stage.stage_id,
                    engine_id: stage.engine_id,
                    command: EngineCommand {
                        env: engine_env.clone(),
                        program: stage.program,
                        args: stage.args,
                    },
                    artifact_name: stage.artifact_name,
                    params: stage.params,
                    backoff,
                    required_vram_mb: stage.required_vram_mb,
                    validation: stage.validation,
                }
            })
            .collect();
        let request = JobRequest {
            job: stored.job,
            stages,
            translation: None,
            stt: None,
            stt_translation: None,
            subtitle_output: None,
            priority: 0,
        };
        Ok(self.submit_claimed(request, options, guard, None))
    }

    pub async fn run_preview_sample(
        &self,
        media_tools: &MediaTools,
        request: PreviewSampleRequest,
        cancel: CancellationToken,
    ) -> Result<PreviewSampleResult, PipelineError> {
        self.run_preview_stages(
            media_tools,
            PreviewStagesRequest {
                hardware_tier: None,
                source_media: request.source_media,
                sample: request.sample,
                stages: vec![VideoStageSpec::watermark_lama(
                    request.engine_command,
                    request.params,
                )?],
                private_mode: request.private_mode,
                frame_samples: request.frame_samples,
            },
            cancel,
        )
        .await
    }

    pub async fn run_preview_stages(
        &self,
        media_tools: &MediaTools,
        request: PreviewStagesRequest,
        cancel: CancellationToken,
    ) -> Result<PreviewSampleResult, PipelineError> {
        self.preview(
            media_tools,
            request,
            cancel,
            None::<fn(&str, Stage, hinomo_core::ipc::ProgressReport)>,
        )
        .await
    }

    pub async fn run_preview_sample_with_control(
        &self,
        media_tools: &MediaTools,
        request: PreviewStagesRequest,
        cancel: CancellationToken,
        on_progress: impl FnMut(&str, Stage, hinomo_core::ipc::ProgressReport) + Send,
    ) -> Result<PreviewSampleResult, PipelineError> {
        self.preview(media_tools, request, cancel, Some(on_progress))
            .await
    }

    async fn preview(
        &self,
        media_tools: &MediaTools,
        request: PreviewStagesRequest,
        cancel: CancellationToken,
        mut on_progress: Option<impl FnMut(&str, Stage, hinomo_core::ipc::ProgressReport) + Send>,
    ) -> Result<PreviewSampleResult, PipelineError> {
        hinomo_core::domain::StageOrder::new(request.stages.iter().map(|s| s.stage).collect())?;
        if request.stages.is_empty() || request.stages.iter().any(|s| !s.stage.is_video()) {
            return Err(PipelineError::InvalidStagePlan(
                "preview requires video stages",
            ));
        }
        let source_path = self
            .inner
            .validate_job_path(request.source_media.path())
            .map_err(|_| {
                PipelineError::Supervisor(crate::supervisor::SupervisorError::InvalidRequest)
            })?;
        let mut after_path = source_path.clone();
        let range = request.sample.range();
        let mut lease = self
            .inner
            .gpu
            .acquire(false, Turn::PREVIEW, &cancel)
            .await
            .map_err(|error| match error {
                SchedulerError::Cancelled => PipelineError::Cancelled,
                SchedulerError::GpuUnavailable => PipelineError::GpuUnavailable,
                _ => PipelineError::Supervisor(crate::supervisor::SupervisorError::InvalidRequest),
            })?;

        let mut workspace = self.inner.private.create()?;
        let preview_id = format!("preview-{}", Uuid::new_v4());
        for (index, stage) in request.stages.into_iter().enumerate() {
            let required_vram_mb = self
                .inner
                .catalog
                .gpu_requirement(&stage.engine_id, Some(stage.stage), stage.required_vram_mb)
                .map_err(|_| PipelineError::InvalidStagePlan("invalid preview engine"))?;
            let params = crate::pipeline::resolve_video_params(
                &self.inner.catalog,
                &stage.engine_id,
                request.hardware_tier,
                &stage.params,
            )?;
            let (output_path, validation) = video_output(
                &stage.engine_id,
                CheckpointMode::default(),
                PathBuf::from(format!("preview-{index}.mkv")),
                crate::pipeline::video_artifact_validation(stage.stage, &params)?,
            );
            let attempt = AttemptRequest {
                command: stage.engine_command,
                job_id: preview_id.clone(),
                stage_id: format!("preview-{index}"),
                spec: RunSpec {
                    engine_id: stage.engine_id.clone(),
                    attempt: NonZeroU32::MIN,
                    source_media: SourceMedia::new(&after_path)?,
                    output_path,
                    clip_range: (index == 0).then_some(range),
                    private_mode: request.private_mode,
                    params,
                },
                work_root: workspace.path().to_path_buf(),
                required_vram_mb: if lease.recovering {
                    required_vram_mb.max(1)
                } else {
                    required_vram_mb
                },
                validation,
            };

            let raw_report = if let Some(emit) = &mut on_progress {
                let (tx, mut rx) = broadcast::channel::<IpcEvent>(256);
                let supervisor = self.inner.supervisor.for_interactive_preview();
                let execute = supervisor.execute_with_events(attempt, cancel.clone(), Some(tx));
                let forward = async {
                    loop {
                        match rx.recv().await {
                            Ok(event) => {
                                if let EventBody::Progress { report } = event.body {
                                    emit(&stage.engine_id, stage.stage, report);
                                }
                            }
                            Err(broadcast::error::RecvError::Lagged(_)) => continue,
                            Err(broadcast::error::RecvError::Closed) => break,
                        }
                    }
                };
                tokio::join!(execute, forward).0
            } else {
                self.inner.supervisor.execute(attempt, cancel.clone()).await
            };
            let report = self
                .inner
                .accept_preview_attempt(&mut workspace, raw_report)?;
            if report.available_before_mb.is_some() {
                lease.confirm_recovered();
            }

            let artifact = match report.disposition {
                AttemptDisposition::Completed(artifact) => artifact,
                AttemptDisposition::Cancelled => {
                    workspace.cleanup()?;
                    return Err(PipelineError::Cancelled);
                }
                AttemptDisposition::Failed { code, message } => {
                    workspace.cleanup()?;
                    return Err(PipelineError::EngineFailed {
                        code: format!("{code:?}"),
                        message,
                    });
                }
            };

            after_path = artifact.path().to_path_buf();
        }
        drop(lease);
        let extracted = crate::pipeline::extract_preview_pairs_cancellable(
            media_tools,
            &source_path,
            &after_path,
            range,
            request.frame_samples.clamp(1, 5),
            &cancel,
        )
        .await;
        if matches!(
            extracted,
            Err(PipelineError::Supervisor(
                crate::supervisor::SupervisorError::TreeTermination
            ))
        ) {
            eprintln!("preview extraction termination unconfirmed, preserving workspace");
            workspace.preserve_unconfirmed();
        } else {
            workspace.cleanup()?;
        }
        if extracted.is_ok() && cancel.is_cancelled() {
            return Err(PipelineError::Cancelled);
        }
        extracted
    }
}

pub(crate) fn workspace_roots_overlap(general: &Path, private: &Path) -> bool {
    #[cfg(windows)]
    {
        // Windows paths can refer to the same directory with different casing.
        let general = PathBuf::from(general.to_string_lossy().to_lowercase());
        let private = PathBuf::from(private.to_string_lossy().to_lowercase());
        general.starts_with(&private) || private.starts_with(&general)
    }
    #[cfg(not(windows))]
    {
        general.starts_with(private) || private.starts_with(general)
    }
}

fn canonicalize_if_present(path: &Path) -> io::Result<Option<PathBuf>> {
    match path.canonicalize() {
        Ok(path) => Ok(Some(path)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => match fs::symlink_metadata(path) {
            Err(metadata_error) if metadata_error.kind() == io::ErrorKind::NotFound => Ok(None),
            _ => Err(error),
        },
        Err(error) => Err(error),
    }
}

pub(crate) fn normalize_job_path(path: &Path) -> io::Result<PathBuf> {
    let mut prefix = std::path::absolute(path)?;
    let mut missing: Vec<OsString> = Vec::new();
    let mut resolved = loop {
        if let Some(existing) = canonicalize_if_present(&prefix)? {
            break existing;
        }
        match prefix.components().next_back() {
            Some(Component::Normal(name)) => missing.push(name.to_os_string()),
            Some(Component::ParentDir) => missing.push("..".into()),
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "unresolvable path",
                ))
            }
        }
        if !prefix.pop() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "unresolvable path",
            ));
        }
    };
    for component in missing.into_iter().rev() {
        if component == ".." {
            resolved.pop();
        } else {
            resolved.push(component);
        }
        if let Some(existing) = canonicalize_if_present(&resolved)? {
            resolved = existing;
        }
    }
    Ok(resolved)
}

struct VideoResult {
    artifact: Option<ValidatedArtifact>,
    streams: Option<SourceStreams>,
    engine_id: Option<String>,
    attempts: Vec<AttemptReport>,
    failure: Option<SchedulerError>,
    /// Keeps the job's place in the GPU queue for the final encoding.
    encoder_turn: Option<Registration>,
}

struct SourceStreams {
    duration_ms: (u64, u64),
    audio_copy: bool,
    output_audio_codecs: Vec<String>,
}

async fn source_streams(
    tools: &MediaTools,
    path: &Path,
    clip: Option<hinomo_core::domain::ClipRange>,
    cancel: &CancellationToken,
) -> Result<SourceStreams, SchedulerError> {
    let mut info =
        ValidatedArtifact::probe_path(path, tools, std::time::Duration::from_secs(10)).await?;
    if info.needs_video_duration_scan() {
        let decoded =
            ValidatedArtifact::run_video_check(tools.strict_decode_command(path), &info, cancel)
                .await;
        if cancel.is_cancelled() {
            return Err(SchedulerError::Cancelled);
        }
        info.video_duration_ms = Some(
            ArtifactExpectation::decoded_duration_ms(&decoded?)
                .map_err(|_| SchedulerError::InvalidJob)?,
        );
    }
    let audio_copy = info.audio_mp4_copy_compatible();
    Ok(SourceStreams {
        duration_ms: info
            .expected_duration_bounds(clip)
            .map_err(|_| SchedulerError::InvalidJob)?,
        audio_copy,
        output_audio_codecs: if audio_copy {
            info.audio_codecs
        } else {
            vec!["aac".into(); info.audio_codecs.len()]
        },
    })
}

fn resume_validation(mut validation: ArtifactValidation) -> ArtifactValidation {
    if let ArtifactValidation::Media(expected) = &mut validation {
        expected.video_codec = None;
        expected.allowed_video_codecs = Some(vec![
            "ffv1".into(),
            "hevc".into(),
            "h264".into(),
            "av1".into(),
        ]);
    }
    validation
}

fn checkpoint_output(stage: &VideoStage) -> Result<(PathBuf, ArtifactValidation), SchedulerError> {
    let mode = stage
        .params
        .get(CHECKPOINT_PARAM)
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|_| SchedulerError::InvalidJob)?
        .unwrap_or_default();
    Ok(video_output(
        &stage.engine_id,
        mode,
        stage.artifact_name.clone(),
        stage.validation.clone(),
    ))
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct SubtitleResult {
    original_track: Option<SubtitleTrack>,
    track: Option<SubtitleTrack>,
    untranslated: usize,
}
type Machine = Arc<Mutex<JobStateMachine>>;

struct LocalBranch<'a> {
    turn: Turn,
    machine: &'a Machine,
    cancel: &'a CancellationToken,
    video_finished: &'a Arc<AtomicBool>,
}

impl SchedulerInner {
    fn accept_preview_attempt(
        &self,
        workspace: &mut crate::privacy::PrivateWorkspace,
        raw_report: Result<AttemptReport, crate::supervisor::SupervisorError>,
    ) -> Result<AttemptReport, PipelineError> {
        match self.gpu.accept_attempt(workspace.path(), raw_report) {
            Ok(report) => Ok(report),
            Err(SchedulerError::GpuUnavailable) => {
                workspace.preserve_unconfirmed();
                Err(PipelineError::GpuUnavailable)
            }
            Err(_) => Err(PipelineError::EngineFailed {
                code: "ENGINE_CRASH".into(),
                message: "preview Engine execution failed".into(),
            }),
        }
    }

    fn validate_job_path(&self, path: &Path) -> Result<PathBuf, SchedulerError> {
        let path = normalize_job_path(path).map_err(|_| SchedulerError::InvalidJob)?;
        if workspace_roots_overlap(&path, &self.work_root)
            || workspace_roots_overlap(&path, self.private.root())
        {
            return Err(SchedulerError::InvalidJob);
        }
        Ok(path)
    }

    fn prepare_output_directory(&self, path: &Path) -> Result<PathBuf, SchedulerError> {
        let directory = self.validate_job_path(path)?;
        fs::create_dir_all(&directory)?;
        self.validate_job_path(&directory)
    }

    async fn run(
        self: Arc<Self>,
        mut request: JobRequest,
        options: SubmitOptions,
        turn: Turn,
        user_cancel: CancellationToken,
        recovery: Option<&RecoverySession>,
    ) -> Result<JobResult, SchedulerError> {
        if !request.stages.is_empty() || request.stt.is_some() {
            self.gpu.check_tree()?;
        }
        let source = request.job.source_media.path();
        let source_path = self.validate_job_path(source)?;
        let output_directory = self.validate_job_path(&request.job.output_directory)?;
        for stage in &mut request.stages {
            stage.required_vram_mb = self
                .catalog
                .gpu_requirement(&stage.engine_id, Some(stage.stage), stage.required_vram_mb)
                .map_err(|_| SchedulerError::InvalidJob)?;
            let defaults = self
                .catalog
                .get(&stage.engine_id)
                .map(|entry| serde_json::to_value(&entry.default_params))
                .transpose()
                .map_err(|_| SchedulerError::InvalidJob)?;
            let empty = Map::new();
            let defaults = defaults
                .as_ref()
                .and_then(Value::as_object)
                .unwrap_or(&empty);
            stage.params = crate::pipeline::resolve_video_params(
                &self.catalog,
                &stage.engine_id,
                None,
                &stage.params,
            )
            .map_err(|_| SchedulerError::InvalidJob)?;
            stage.params.remove("backoff");
            stage.backoff = stage
                .backoff
                .with_engine_floor(&stage.engine_id)
                .with_effective_constraint(defaults)
                .with_effective_constraint(&stage.params);
        }
        if let Some(stt) = &mut request.stt {
            if stt.stage_id.trim().is_empty() {
                return Err(SchedulerError::InvalidJob);
            }
            let has_json_ext = stt
                .artifact_name
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("json"));
            if !has_json_ext {
                return Err(SchedulerError::InvalidJob);
            }
            stt.required_vram_mb = self
                .catalog
                .gpu_requirement(
                    &stt.engine_id,
                    Some(Stage::SpeechRecognition),
                    stt.required_vram_mb,
                )
                .map_err(|_| SchedulerError::InvalidJob)?;
            let defaults = self
                .catalog
                .get(&stt.engine_id)
                .map(|entry| serde_json::to_value(&entry.default_params))
                .transpose()
                .map_err(|_| SchedulerError::InvalidJob)?;
            let empty = Map::new();
            let defaults = defaults
                .as_ref()
                .and_then(Value::as_object)
                .unwrap_or(&empty);
            stt.params = OomBackoffPolicy::effective_params(defaults, &stt.params);
        }
        if request.stt.is_some() && request.translation.is_some() {
            return Err(SchedulerError::InvalidJob);
        }
        if request.stt_translation.is_some() && request.stt.is_none() {
            return Err(SchedulerError::InvalidJob);
        }
        let job = &request.job;
        if job.id.is_empty()
            || request
                .stages
                .iter()
                .map(|stage| stage.stage)
                .collect::<Vec<_>>()
                != job.stage_order.stages()
            || request.stages.iter().any(|stage| stage.stage_id.is_empty())
        {
            return Err(SchedulerError::InvalidJob);
        }
        let distinct: std::collections::HashSet<_> =
            request.stages.iter().map(|stage| &stage.stage_id).collect();
        if distinct.len() != request.stages.len() {
            return Err(SchedulerError::InvalidJob);
        }
        let subtitles_enabled = request.translation.is_some()
            || request.stt.is_some()
            || request.stt_translation.is_some();
        let mut state = JobStateMachine::new(!request.stages.is_empty(), subtitles_enabled)
            .map_err(|_| SchedulerError::InvalidJob)?;
        disk::preflight(
            if job.private_mode.0 {
                self.private.root()
            } else {
                &self.work_root
            },
            &output_directory,
            !request.stages.is_empty() || options.final_encode.is_some(),
        )?;
        state.start().map_err(|_| SchedulerError::State)?;
        let machine = Arc::new(Mutex::new(state));
        let mut private_workspace = if job.private_mode.0 {
            Some(self.private.create()?)
        } else {
            None
        };
        let mosaic = request
            .stages
            .iter()
            .find(|stage| crate::pipeline::is_kukkiri(&stage.engine_id));
        let mut recovery_meta = if let (Some(private), Some(encode), Some(mosaic)) =
            (&private_workspace, &options.final_encode, mosaic)
        {
            let contract = OutputContract {
                final_video_engine_id: request.stages.last().map(|stage| stage.engine_id.clone()),
                mosaic_engine_id: Some(mosaic.engine_id.clone()),
                final_codec: encode.codec,
                stage_order: job.stage_order.stages().to_vec(),
                expected_stage_count: request.stages.len()
                    + usize::from(request.stt.is_some())
                    + usize::from(
                        request.translation.is_some() || request.stt_translation.is_some(),
                    ),
                has_subtitle_pipeline: subtitles_enabled,
                subtitle_options: request.subtitle_output.clone(),
                ..Default::default()
            };
            let meta = RecoveryMeta::capture(
                &self.supervisor.media_tools.get(),
                &source_path,
                job.clip_range,
                contract,
            )?;
            if let Some(session) = recovery {
                session.prepare_parts(&meta)?;
            } else {
                meta.save(private.path())?;
            }
            Some(meta)
        } else {
            None
        };
        let workspace = if let Some(private) = &private_workspace {
            self.memory.begin(&job.id)?;
            private.path().to_path_buf()
        } else {
            let proposed = self.work_root.join(Uuid::new_v4().to_string());
            fs::create_dir(&proposed)?;
            let stored_plan: Vec<StoredStagePlan> = request
                .stages
                .iter()
                .map(|stage| StoredStagePlan {
                    stage: stage.stage,
                    stage_id: stage.stage_id.clone(),
                    engine_id: stage.engine_id.clone(),
                    program: stage.command.program.clone(),
                    args: stage.command.args.clone(),
                    artifact_name: stage.artifact_name.clone(),
                    params: stage.params.clone(),
                    validation: stage.validation.clone(),
                    backoff: format!("{:?}", stage.backoff.batch_constraint),
                    min_tile_size: (stage.backoff.min_tile_size > 1)
                        .then_some(stage.backoff.min_tile_size),
                    required_vram_mb: stage.required_vram_mb,
                })
                .collect();
            let plan =
                serde_json::to_string(&stored_plan).map_err(|_| SchedulerError::InvalidJob)?;
            let sqlite = self.sqlite.clone();
            let registered_job = job.clone();
            let proposed_workspace = proposed.clone();
            let final_codec = options
                .final_encode
                .as_ref()
                .map(|cfg| cfg.codec.codec_name().to_owned());
            let has_subtitle_pipeline = request.stt.is_some()
                || request.translation.is_some()
                || request.stt_translation.is_some()
                || request.subtitle_output.is_some();
            let registration = tokio::task::spawn_blocking(move || {
                sqlite.begin_with_plan_codec_and_subtitle(
                    &registered_job,
                    &proposed_workspace,
                    &plan,
                    final_codec.as_deref(),
                    has_subtitle_pipeline,
                )
            })
            .await
            .map_err(|_| SchedulerError::Worker)?;
            let workspace = match registration {
                Ok(path) => path,
                Err(error) => {
                    let _ = fs::remove_dir(&proposed);
                    return Err(error.into());
                }
            };
            if workspace != proposed {
                fs::remove_dir(&proposed)?;
            }
            let workspace = workspace.canonicalize()?;
            if !workspace.starts_with(&self.work_root) || workspace == self.work_root {
                return Err(SchedulerError::InvalidJob);
            }
            workspace
        };
        let work_cancel = user_cancel.child_token();
        let video_finished = Arc::new(AtomicBool::new(request.stages.is_empty()));
        let progress_tx = options.progress.clone();
        let mut all_attempts = Vec::new();
        let mut stt_failure: Option<SchedulerError> = None;
        let mut active_translation = request.translation.clone();
        let mut stt_preloaded_track: Option<SubtitleTrack> = None;

        if let Some(stt_spec) = &request.stt {
            match self
                .run_stt(
                    &request,
                    turn,
                    stt_spec,
                    &workspace,
                    &source_path,
                    &work_cancel,
                    progress_tx.as_ref(),
                )
                .await
            {
                Ok((track, attempt)) => {
                    all_attempts.push(attempt);
                    if let Some(cfg) = request.stt_translation.clone() {
                        active_translation = Some(cfg.into_plan(track));
                    } else {
                        stt_preloaded_track = Some(track);
                    }
                }
                Err((error, maybe_attempt)) => {
                    if let Some(attempt) = maybe_attempt {
                        all_attempts.push(*attempt);
                    }
                    stt_failure = Some(error);
                    work_cancel.cancel();
                }
            }
        }

        let (video, subtitles) = if stt_failure.is_some() {
            (
                VideoResult {
                    artifact: None,
                    streams: None,
                    engine_id: None,
                    attempts: Vec::new(),
                    failure: None,
                    encoder_turn: None,
                },
                Ok(SubtitleResult {
                    original_track: None,
                    track: None,
                    untranslated: 0,
                }),
            )
        } else {
            let video = async {
                let result = self
                    .run_video(
                        &request,
                        turn,
                        // A translation can still need minutes, and the GPU must not stay idle.
                        options.final_encode.is_some() && active_translation.is_none(),
                        &workspace,
                        &source_path,
                        &machine,
                        &work_cancel,
                        &video_finished,
                        progress_tx.as_ref(),
                    )
                    .await;
                if result.failure.is_some() {
                    work_cancel.cancel();
                }
                result
            };
            let subtitles = async {
                let result = self
                    .run_subtitles(
                        &request,
                        turn,
                        active_translation.as_ref(),
                        stt_preloaded_track.as_ref(),
                        &machine,
                        &work_cancel,
                        &video_finished,
                    )
                    .await;
                if result.is_err() {
                    work_cancel.cancel();
                }
                result
            };
            tokio::join!(video, subtitles)
        };
        all_attempts.extend(video.attempts);
        let mut failure = stt_failure.or(video.failure).or_else(|| {
            subtitles
                .as_ref()
                .err()
                .map(|_| SchedulerError::StageFailed)
        });
        let subtitles = subtitles.unwrap_or(SubtitleResult {
            original_track: None,
            track: None,
            untranslated: 0,
        });
        let mut state = if user_cancel.is_cancelled() {
            JobState::Cancelled
        } else if failure.is_some() {
            JobState::Failed
        } else {
            machine.lock().unwrap().state()
        };
        if state == JobState::Running || state == JobState::Queued {
            state = JobState::Failed;
            failure = Some(SchedulerError::State);
        }
        if state != JobState::Completed {
            let mut core = machine.lock().unwrap();
            if core.state() == JobState::Running {
                if state == JobState::Cancelled {
                    let _ = core.cancel();
                } else {
                    let _ = core.fail();
                }
            }
        }
        let mut outputs = Vec::new();
        if state == JobState::Completed && !job.private_mode.0 {
            if let Err(error) = self.verify_job_source(job).await {
                state = JobState::Failed;
                failure = Some(error);
            }
        }
        if state == JobState::Completed
            && recovery_meta
                .as_ref()
                .is_some_and(|meta| !meta.valid(self.private.root()))
        {
            state = JobState::Failed;
            failure = Some(SchedulerError::NotResumable);
        }
        if state == JobState::Completed && recovery.is_none() {
            if let Some(meta) = &mut recovery_meta {
                let saved = video
                    .artifact
                    .as_ref()
                    .filter(|_| !meta.contract.has_subtitle_pipeline || subtitles.track.is_some())
                    .ok_or(SchedulerError::StageFailed)
                    .and_then(|artifact| {
                        meta.complete(&workspace, artifact.path(), &subtitles)
                            .map_err(Into::into)
                    });
                if let Err(error) = saved {
                    state = JobState::Failed;
                    failure = Some(error);
                }
            }
        }
        if state == JobState::Completed {
            let subtitle_stem = subtitle_output_stem(&source_path, job.private_mode.0);
            let published = match (options.final_encode.as_ref(), video.artifact.as_ref()) {
                (Some(final_encode), Some(video_artifact)) => {
                    let report = EncodeProgress::new(
                        options.progress.clone(),
                        &job.id,
                        final_encode.codec,
                        job.private_mode.0,
                    );
                    report.encoding(0, 1);
                    let reserved = video.encoder_turn.unwrap_or_else(|| self.gpu.reserve(turn));
                    let encoded = async {
                        let directory = self.prepare_output_directory(&output_directory)?;
                        let lease = self
                            .gpu
                            .acquire_encoder(&self.supervisor, reserved, &user_cancel)
                            .await?;
                        publish_encoded_outputs(
                            lease,
                            &directory,
                            &workspace,
                            video_artifact,
                            video.engine_id.as_deref(),
                            &source_path,
                            &subtitle_stem,
                            job.clip_range,
                            video.streams,
                            recovery_meta.as_ref().is_some_and(|meta| meta.has_audio),
                            job.private_mode.0,
                            final_encode,
                            subtitles.original_track.as_ref(),
                            subtitles.track.as_ref(),
                            request.subtitle_output.as_ref(),
                            &report,
                            &user_cancel,
                        )
                        .await
                    }
                    .await;
                    if encoded.is_ok() {
                        report.send(1, 1, None);
                    }
                    encoded
                }
                _ => self
                    .prepare_output_directory(&output_directory)
                    .and_then(|directory| {
                        publish_outputs(
                            &directory,
                            &subtitle_stem,
                            video.artifact.as_ref(),
                            subtitles.original_track.as_ref(),
                            subtitles.track.as_ref(),
                            request.subtitle_output.as_ref(),
                        )
                    }),
            };
            match published {
                Ok(published) => outputs = published,
                Err(SchedulerError::Cancelled) => {
                    state = JobState::Cancelled;
                    failure = Some(SchedulerError::Cancelled);
                }
                Err(error) => {
                    state = JobState::Failed;
                    failure = Some(error);
                }
            }
        }
        if self.gpu.must_preserve(&workspace) {
            if let Some(mut private) = private_workspace.take() {
                private.preserve_unconfirmed();
            }
            state = JobState::Failed;
            failure = Some(SchedulerError::GpuUnavailable);
        }
        let stored = if job.private_mode.0 {
            self.memory.finish(&job.id)
        } else {
            self.sqlite
                .finish(&job.id, state, &outputs, subtitles.untranslated)
        };
        if let Err(error) = stored {
            for output in &outputs {
                let _ = fs::remove_file(&output.path);
            }
            return Err(error.into());
        }
        if let Some(private) = &mut private_workspace {
            if state == JobState::Failed && recovery_meta.is_some() && recovery.is_none() {
                private.retain_recoverable()?;
            } else {
                private.cleanup()?;
            }
        } else if matches!(state, JobState::Completed | JobState::Cancelled) {
            let _ = self
                .sqlite
                .cleanup_finished_workspace(&job.id, &self.work_root);
        }
        if state == JobState::Completed {
            self.hook.completed(&job.id);
        }
        Ok(JobResult {
            job_id: job.id.clone(),
            state,
            outputs,
            subtitle_track: subtitles.track,
            untranslated_count: subtitles.untranslated,
            attempts: all_attempts,
            failure: failure.map(|error| error.to_string()),
        })
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_stt(
        &self,
        request: &JobRequest,
        turn: Turn,
        stt: &SttStageSpec,
        workspace: &Path,
        source_path: &Path,
        cancel: &CancellationToken,
        progress: Option<&mpsc::UnboundedSender<JobProgressUpdate>>,
    ) -> Result<(SubtitleTrack, AttemptReport), (SchedulerError, Option<Box<AttemptReport>>)> {
        let source = SourceMedia::new(self.validate_job_path(source_path).map_err(|e| (e, None))?)
            .map_err(|_| (SchedulerError::InvalidJob, None))?;
        let mut lease = self
            .gpu
            .acquire(false, turn, cancel)
            .await
            .map_err(|e| (e, None))?;
        let spec = RunSpec {
            engine_id: stt.engine_id.clone(),
            attempt: NonZeroU32::MIN,
            source_media: source,
            output_path: stt.artifact_name.clone(),
            clip_range: request.job.clip_range,
            private_mode: request.job.private_mode,
            params: stt.params.clone(),
        };
        let (observer, forwarder) = if let Some(tx) = progress {
            let (event_tx, event_rx) = broadcast::channel::<IpcEvent>(128);
            let handle = spawn_progress_forwarder(
                event_rx,
                tx.clone(),
                request.job.id.clone(),
                stt.stage_id.clone(),
            );
            (Some(event_tx), Some(handle))
        } else {
            (None, None)
        };
        let raw_report = self
            .supervisor
            .execute_with_events(
                AttemptRequest {
                    command: stt.command.clone(),
                    job_id: request.job.id.clone(),
                    stage_id: stt.stage_id.clone(),
                    spec,
                    work_root: workspace.into(),
                    required_vram_mb: if lease.recovering {
                        stt.required_vram_mb.max(1)
                    } else {
                        stt.required_vram_mb
                    },
                    validation: ArtifactValidation::NonEmptyFile,
                },
                cancel.clone(),
                observer,
            )
            .await;
        if let Some(handle) = forwarder {
            let _ = handle.await;
        }
        let report = self
            .gpu
            .accept_attempt(workspace, raw_report)
            .map_err(|e| (e, None))?;
        if report.available_before_mb.is_some() {
            lease.confirm_recovered();
        }
        drop(lease);

        match report.disposition.clone() {
            AttemptDisposition::Completed(artifact) => {
                let bytes = match fs::read(artifact.path()) {
                    Ok(bytes) => bytes,
                    Err(_) => return Err((SchedulerError::StageFailed, Some(Box::new(report)))),
                };
                match parse_stt_track_json(&bytes) {
                    Ok(track) => Ok((track, report)),
                    Err(_) => Err((SchedulerError::StageFailed, Some(Box::new(report)))),
                }
            }
            AttemptDisposition::Cancelled => {
                Err((SchedulerError::Cancelled, Some(Box::new(report))))
            }
            AttemptDisposition::Failed { .. } => {
                Err((SchedulerError::StageFailed, Some(Box::new(report))))
            }
        }
    }

    async fn verify_job_source(&self, job: &Job) -> Result<(), SchedulerError> {
        let sqlite = self.sqlite.clone();
        let job = job.clone();
        tokio::task::spawn_blocking(move || sqlite.verify_source(&job))
            .await
            .map_err(|_| SchedulerError::Worker)??;
        Ok(())
    }

    fn commit_video_checkpoint(
        &self,
        request: &JobRequest,
        index: usize,
        previous: Option<&ValidatedArtifact>,
        verified: &ValidatedArtifact,
    ) -> Result<(), SchedulerError> {
        let job = &request.job;
        let stage_id = &request.stages[index].stage_id;
        if job.private_mode.0 {
            self.memory.commit_checkpoint(&job.id, stage_id, verified)?;
        } else {
            self.sqlite.commit_checkpoint(&job.id, stage_id, verified)?;
        }
        if let Some(previous) = previous.filter(|prev| prev.path() != verified.path()) {
            if let Err(error) = fs::remove_file(previous.path()) {
                if error.kind() != io::ErrorKind::NotFound {
                    eprintln!("previous checkpoint retained: {}", error.kind());
                    return Ok(());
                }
            }
            let prev_stage_id = &request.stages[index - 1].stage_id;
            if job.private_mode.0 {
                self.memory.delete_checkpoint(&job.id, prev_stage_id)?;
            } else {
                self.sqlite.delete_checkpoint(&job.id, prev_stage_id)?;
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_video(
        &self,
        request: &JobRequest,
        turn: Turn,
        reserve_encoder: bool,
        workspace: &Path,
        source_path: &Path,
        machine: &Machine,
        cancel: &CancellationToken,
        video_finished: &AtomicBool,
        progress: Option<&mpsc::UnboundedSender<JobProgressUpdate>>,
    ) -> VideoResult {
        let mut artifact: Option<ValidatedArtifact> = None;
        let mut next_turn = None;
        let mut streams = None;
        let mut attempts = Vec::new();
        let result: Result<(), SchedulerError> = async {
            if request.stages.is_empty() {
                return Ok(());
            }
            let mut outputs = request
                .stages
                .iter()
                .map(checkpoint_output)
                .collect::<Result<Vec<_>, _>>()?;
            if outputs
                .iter()
                .any(|(_, v)| matches!(v, ArtifactValidation::Media(_)))
            {
                let source = source_streams(
                    &self.supervisor.media_tools.get(),
                    source_path,
                    request.job.clip_range,
                    cancel,
                )
                .await?;
                for (_, validation) in &mut outputs {
                    if let ArtifactValidation::Media(expected) = validation {
                        expected
                            .constrain_duration(source.duration_ms)
                            .map_err(|_| SchedulerError::InvalidJob)?;
                    }
                }
                streams = Some(source);
            }
            let checkpoints = if request.job.private_mode.0 {
                Vec::new()
            } else {
                self.sqlite.checkpoints(&request.job.id)?
            };
            let mut start = 0;
            for index in (0..request.stages.len()).rev() {
                if cancel.is_cancelled() {
                    return Err(SchedulerError::Cancelled);
                }
                let stage = &request.stages[index];
                let Some(previous) = checkpoints
                    .iter()
                    .find(|entry| entry.stage_id == stage.stage_id)
                    .and_then(|entry| {
                        ValidatedArtifact::from_existing(workspace, &entry.path).ok()
                    })
                else {
                    continue;
                };
                let validation = resume_validation(outputs[index].1.clone());
                let slot = check_slot(cancel).await;
                let verified = previous
                    .verify_media(
                        &self.supervisor.media_tools.get(),
                        &validation,
                        std::time::Duration::from_secs(5),
                        cancel,
                    )
                    .await;
                drop(slot);
                if verified.is_err() {
                    continue;
                }
                start = index + 1;
                artifact = Some(previous);
                if let Some(tx) = progress {
                    for reused in &request.stages[..start] {
                        let _ = tx.send(JobProgressUpdate {
                            job_id: request.job.id.clone(),
                            stage_id: reused.stage_id.clone(),
                            phase: "checkpoint_reused".into(),
                            completed: 1,
                            total: 1,
                            message: Some("skipped stage using saved checkpoint".into()),
                        });
                    }
                }
                break;
            }
            for (index, stage) in request.stages.iter().enumerate().skip(start) {
                if cancel.is_cancelled() {
                    return Err(SchedulerError::Cancelled);
                }
                let (output_path, validation) = &outputs[index];
                let mut params = stage.params.clone();
                params.remove(CHECKPOINT_PARAM);
                let source = match &artifact {
                    Some(artifact) => {
                        SourceMedia::new(artifact.path()).map_err(|_| SchedulerError::InvalidJob)?
                    }
                    None => SourceMedia::new(self.validate_job_path(source_path)?)
                        .map_err(|_| SchedulerError::InvalidJob)?,
                };
                let clip_range = if artifact.is_some() {
                    None
                } else {
                    request.job.clip_range
                };
                let mut lease = Some(
                    next_turn
                        .take()
                        .unwrap_or_else(|| self.gpu.reserve(turn))
                        .wait(cancel)
                        .await?,
                );

                let mut attempt = 1;
                let mut backoff_delta = None;
                loop {
                    let spec = RunSpec {
                        engine_id: stage.engine_id.clone(),
                        attempt: NonZeroU32::new(attempt).unwrap(),
                        source_media: source.clone(),
                        output_path: output_path.clone(),
                        clip_range,
                        private_mode: request.job.private_mode,
                        params: params.clone(),
                    };
                    let (observer, forwarder) = if let Some(tx) = progress {
                        let (event_tx, event_rx) = broadcast::channel::<IpcEvent>(128);
                        let handle = spawn_progress_forwarder(
                            event_rx,
                            tx.clone(),
                            request.job.id.clone(),
                            stage.stage_id.clone(),
                        );
                        (Some(event_tx), Some(handle))
                    } else {
                        (None, None)
                    };
                    let recovering = lease.as_ref().is_some_and(|lease| lease.recovering);
                    // The next job can use the GPU while the processor checks this output.
                    let release = |memory_confirmed: bool| {
                        if let Some(mut lease) = lease.take() {
                            if memory_confirmed {
                                lease.confirm_recovered();
                            }
                        }
                    };
                    let report = self
                        .supervisor
                        .execute_attempt(
                            AttemptRequest {
                                command: stage.command.clone(),
                                job_id: request.job.id.clone(),
                                stage_id: stage.stage_id.clone(),
                                spec,
                                work_root: workspace.into(),
                                required_vram_mb: if recovering {
                                    stage.required_vram_mb.max(1)
                                } else {
                                    stage.required_vram_mb
                                },
                                validation: validation.clone(),
                            },
                            cancel.clone(),
                            observer,
                            Some(Box::new(release)),
                        )
                        .await;
                    if let Some(handle) = forwarder {
                        let _ = handle.await;
                    }
                    let mut report = self.gpu.accept_attempt(workspace, report)?;
                    if let Some(lease) = &mut lease {
                        if report.available_before_mb.is_some() {
                            lease.confirm_recovered();
                        }
                    }
                    report.oom_backoff = backoff_delta;
                    let disposition = report.disposition.clone();
                    attempts.push(report);
                    match disposition {
                        AttemptDisposition::Completed(verified) => {
                            if artifact.is_none() && !request.job.private_mode.0 {
                                self.verify_job_source(&request.job).await?;
                            }
                            self.commit_video_checkpoint(
                                request,
                                index,
                                artifact.as_ref(),
                                &verified,
                            )?;
                            artifact = Some(verified);
                            if index + 1 < request.stages.len() || reserve_encoder {
                                next_turn = Some(self.gpu.reserve(turn));
                            }
                            break;
                        }
                        AttemptDisposition::Failed {
                            code: EngineErrorCode::Oom,
                            ..
                        } => {
                            let current: OomParameters =
                                serde_json::from_value(Value::Object(params.clone()))
                                    .map_err(|_| SchedulerError::InvalidJob)?;
                            match stage.backoff.after_oom(attempt, current) {
                                OomDecision::Retry(delta) => {
                                    let reduced = serde_json::to_value(&delta.after)
                                        .map_err(|_| SchedulerError::InvalidJob)?;
                                    for (key, value) in reduced.as_object().unwrap() {
                                        if !value.is_null() {
                                            params.insert(key.clone(), value.clone());
                                        }
                                    }
                                    if let Some(new_tile) = delta.after.tile_size {
                                        if let Some(overlap) =
                                            params.get("tile_overlap").and_then(Value::as_u64)
                                        {
                                            let max_overlap =
                                                u64::from((new_tile / 2).saturating_sub(1));
                                            if overlap > max_overlap {
                                                params.insert(
                                                    "tile_overlap".into(),
                                                    serde_json::json!(max_overlap),
                                                );
                                            }
                                        }
                                    }
                                    let enc_tile = delta.after.vae_encode_tile_size.or_else(|| {
                                        params
                                            .get("vae_encode_tile_size")
                                            .and_then(Value::as_u64)
                                            .map(|v| v as u32)
                                    });
                                    let dec_tile = delta.after.vae_decode_tile_size.or_else(|| {
                                        params
                                            .get("vae_decode_tile_size")
                                            .and_then(Value::as_u64)
                                            .map(|v| v as u32)
                                    });
                                    let min_vae_tile = match (enc_tile, dec_tile) {
                                        (Some(a), Some(b)) => Some(a.min(b)),
                                        (Some(a), None) | (None, Some(a)) => Some(a),
                                        (None, None) => None,
                                    };
                                    if let Some(min_tile) = min_vae_tile {
                                        if let Some(overlap) =
                                            params.get("vae_overlap").and_then(Value::as_u64)
                                        {
                                            let max_overlap =
                                                u64::from((min_tile / 2).saturating_sub(1));
                                            if overlap > max_overlap {
                                                params.insert(
                                                    "vae_overlap".into(),
                                                    serde_json::json!(max_overlap),
                                                );
                                            }
                                        }
                                    }
                                    params.insert(
                                        "backoff".into(),
                                        serde_json::to_value(&delta)
                                            .map_err(|_| SchedulerError::InvalidJob)?,
                                    );
                                    backoff_delta = Some(delta);
                                    attempt += 1;
                                }
                                OomDecision::Fail => return Err(SchedulerError::StageFailed),
                            }
                        }
                        AttemptDisposition::Cancelled => return Err(SchedulerError::Cancelled),
                        _ => return Err(SchedulerError::StageFailed),
                    }
                }
            }
            self.finish_video(machine, video_finished)?;
            Ok(())
        }
        .await;
        VideoResult {
            streams,
            engine_id: result
                .as_ref()
                .ok()
                .and_then(|_| request.stages.last())
                .map(|stage| stage.engine_id.clone()),
            artifact,
            attempts,
            encoder_turn: next_turn.filter(|_| result.is_ok()),
            failure: result.err(),
        }
    }

    fn finish_video(
        &self,
        machine: &Machine,
        video_finished: &AtomicBool,
    ) -> Result<(), SchedulerError> {
        machine
            .lock()
            .unwrap()
            .finish_branch(JobBranch::Video)
            .map_err(|_| SchedulerError::State)?;
        video_finished.store(true, Ordering::Release);
        self.gpu.notify.notify_waiters();
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_subtitles(
        &self,
        request: &JobRequest,
        turn: Turn,
        plan: Option<&TranslationPlan>,
        preloaded_track: Option<&SubtitleTrack>,
        machine: &Machine,
        cancel: &CancellationToken,
        video_finished: &Arc<AtomicBool>,
    ) -> Result<SubtitleResult, SchedulerError> {
        let Some(plan) = plan else {
            if let Some(track) = preloaded_track {
                machine
                    .lock()
                    .unwrap()
                    .finish_branch(JobBranch::Subtitles)
                    .map_err(|_| SchedulerError::State)?;
                return Ok(SubtitleResult {
                    original_track: Some(track.clone()),
                    track: Some(track.clone()),
                    untranslated: 0,
                });
            }
            return Ok(SubtitleResult {
                original_track: None,
                track: None,
                untranslated: 0,
            });
        };
        let policy = plan
            .policy(&request.job.id, request.job.private_mode)
            .map_err(|_| SchedulerError::InvalidJob)?;
        let original_track = plan.track.clone();
        let mut track = plan.track.clone();
        let mut untranslated = 0;
        let mut remote = JoinSet::new();
        let mut local = JoinSet::new();
        let plan = Arc::new(plan.clone());
        let branch = LocalBranch {
            turn,
            machine,
            cancel,
            video_finished,
        };
        let orchestration: Result<(), SchedulerError> = async {
        for chunk in plan.chunks() {
            match policy.initial_route(chunk.lines.len()) {
                TranslationDecision::Use(TranslationLocation::Remote) => {
                    let service = self.translation.clone();
                    let plan = plan.clone();
                    let id = request.job.id.clone();
                    let private = request.job.private_mode;
                    let cancel = cancel.clone();
                    let gpu = self.gpu.clone();
                    remote.spawn(async move {
                        gpu.wait_unpaused(&cancel).await?;
                        let response = tokio::select! { _ = cancel.cancelled() => return Err(SchedulerError::Cancelled), response = service.translate_chunk(&id, private, &plan, TranslationLocation::Remote, &chunk) => response };
                        Ok::<_, SchedulerError>((chunk, response))
                    });
                }
                TranslationDecision::Use(TranslationLocation::Local) => {
                    self.queue_local(&mut local, request, &branch, plan.clone(), chunk)?
                }
                TranslationDecision::KeepOriginal { untranslated_count } => {
                    untranslated += untranslated_count
                }
                TranslationDecision::Accept => return Err(SchedulerError::State),
            }
        }
        while let Some(result) = remote.join_next().await {
            let (chunk, response) = result.map_err(|_| SchedulerError::Worker)??;
            let decision = match &response {
                Ok(classification) => policy.after_response(
                    TranslationLocation::Remote,
                    classification,
                    chunk.lines.len(),
                ),
                Err(_) => policy.after_failure(TranslationLocation::Remote, chunk.lines.len()),
            };
            match decision {
                TranslationDecision::Accept => {
                    apply_translation(&mut track, &chunk, response.ok().unwrap())?
                }
                TranslationDecision::Use(TranslationLocation::Local) => {
                    self.queue_local(&mut local, request, &branch, plan.clone(), chunk)?
                }
                TranslationDecision::KeepOriginal { untranslated_count } => {
                    untranslated += untranslated_count
                }
                _ => return Err(SchedulerError::State),
            }
        }
        machine
            .lock()
            .unwrap()
            .finish_branch(JobBranch::Subtitles)
            .map_err(|_| SchedulerError::State)?;
        while let Some(result) = local.join_next().await {
            let (chunk, response) = result.map_err(|_| SchedulerError::Worker)??;
            let decision = match &response {
                Ok(classification) => policy.after_response(
                    TranslationLocation::Local,
                    classification,
                    chunk.lines.len(),
                ),
                Err(_) => policy.after_failure(TranslationLocation::Local, chunk.lines.len()),
            };
            match decision {
                TranslationDecision::Accept => {
                    apply_translation(&mut track, &chunk, response.ok().unwrap())?
                }
                TranslationDecision::KeepOriginal { untranslated_count } => {
                    untranslated += untranslated_count
                }
                _ => return Err(SchedulerError::State),
            }
            machine
                .lock()
                .unwrap()
                .finish_local_fallback()
                .map_err(|_| SchedulerError::State)?;
        }
        Ok(())
        }.await;
        if orchestration.is_err() {
            cancel.cancel();
            remote.abort_all();
            while remote.join_next().await.is_some() {}
            while local.join_next().await.is_some() {}
        }
        orchestration?;
        if untranslated < track.cues.len() {
            track.language = plan.target_language.clone();
        }
        Ok(SubtitleResult {
            original_track: Some(original_track),
            track: Some(track),
            untranslated,
        })
    }

    fn queue_local(
        &self,
        local: &mut JoinSet<LocalResult>,
        request: &JobRequest,
        branch: &LocalBranch<'_>,
        plan: Arc<TranslationPlan>,
        chunk: OwnedChunk,
    ) -> Result<(), SchedulerError> {
        branch
            .machine
            .lock()
            .unwrap()
            .enqueue_local_fallback(1)
            .map_err(|_| SchedulerError::State)?;
        let service = self.translation.clone();
        let supervisor = self.supervisor.clone();
        let gpu = self.gpu.clone();
        let cancel = branch.cancel.clone();
        let video_finished = branch.video_finished.clone();
        let id = request.job.id.clone();
        let private = request.job.private_mode;
        let turn = branch.turn;
        local.spawn(async move {
            let mut lease = match gpu.acquire_after_video(turn, &cancel, video_finished).await {
                Ok(lease) => lease,
                Err(SchedulerError::GpuUnavailable) => {
                    return Ok((chunk, Err(crate::translate::TranslateError::Transport)))
                }
                Err(error) => return Err(error),
            };
            if cancel.is_cancelled() {
                return Err(SchedulerError::Cancelled);
            }
            let ready = tokio::select! { _ = cancel.cancelled() => return Err(SchedulerError::Cancelled), result = supervisor.check_available(plan.local_required_vram_mb) => result };
            match ready {
                Ok(Some(_)) => lease.confirm_recovered(),
                _ => return Ok((chunk, Err(crate::translate::TranslateError::Transport))),
            }
            let response = service
                .translate_chunk(&id, private, &plan, TranslationLocation::Local, &chunk)
                .await;
            if matches!(response, Err(crate::translate::TranslateError::Timeout)) {
                gpu.block_local_timeout();
            }
            if cancel.is_cancelled() {
                return Err(SchedulerError::Cancelled);
            }
            Ok((chunk, response))
        });
        Ok(())
    }
}

type LocalResult = Result<
    (
        OwnedChunk,
        Result<ResponseClassification, crate::translate::TranslateError>,
    ),
    SchedulerError,
>;

fn spawn_progress_forwarder(
    mut event_rx: broadcast::Receiver<IpcEvent>,
    forward_tx: mpsc::UnboundedSender<JobProgressUpdate>,
    job_id: String,
    stage_id: String,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            match event_rx.recv().await {
                Ok(event) => {
                    if let EventBody::Progress { report } = event.body {
                        let _ = forward_tx.send(JobProgressUpdate {
                            job_id: job_id.clone(),
                            stage_id: stage_id.clone(),
                            phase: "stage".into(),
                            completed: report.completed(),
                            total: report.total().get(),
                            message: report.message().map(str::to_owned),
                        });
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    })
}

#[allow(clippy::too_many_arguments)]
async fn final_video_command(
    video: &ValidatedArtifact,
    engine_id: Option<&str>,
    source_media: &Path,
    clip_range: Option<hinomo_core::domain::ClipRange>,
    subtitle_path: Option<&Path>,
    subtitle_lang: Option<&str>,
    destination: &Path,
    config: &FinalEncodeConfig,
    audio_copy: bool,
) -> Result<hinomo_media::MediaCommand, hinomo_media::MediaError> {
    let tools = &config.media_tools;
    let copy_video = engine_id.is_some_and(|id| id.starts_with("mosaic-kukkiri-"))
        && destination
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"))
        && video
            .probe_media(tools, std::time::Duration::from_secs(5))
            .await
            .is_ok_and(|info| {
                info.is_mp4_container()
                    && info.video_codec == config.codec.codec_name()
                    && info.pix_fmt.as_deref() == Some("yuv420p")
            });
    tools.final_mux_with_audio_mode(
        video.path(),
        source_media,
        clip_range,
        subtitle_path,
        subtitle_lang,
        destination,
        (!copy_video).then_some(config.codec),
        audio_copy,
    )
}

fn ffmpeg_error_summary(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
    let last = lines.next_back().unwrap_or_default();
    let cause = lines
        .clone()
        .find(|line| {
            let lower = line.to_ascii_lowercase();
            ["could not", "failed", "error", "invalid", "unsupported"]
                .iter()
                .any(|key| lower.contains(key))
        })
        .or_else(|| lines.next_back())
        .unwrap_or_default();
    let clean = |line: &str, limit| {
        line.chars()
            .filter(|c| !c.is_control())
            .take(limit)
            .collect::<String>()
    };
    if cause.is_empty() || cause == last {
        return clean(last, 200);
    }
    let cause = clean(cause, 125);
    let last = clean(last, 197 - cause.chars().count());
    format!("{cause} | {last}")
}

/// Reports the final encoding to the job's progress bar.
#[derive(Clone)]
struct EncodeProgress {
    updates: Option<mpsc::UnboundedSender<JobProgressUpdate>>,
    job_id: String,
    codec: NvencCodec,
    private_mode: bool,
}

impl EncodeProgress {
    fn new(
        updates: Option<mpsc::UnboundedSender<JobProgressUpdate>>,
        job_id: &str,
        codec: NvencCodec,
        private_mode: bool,
    ) -> Self {
        Self {
            updates,
            job_id: job_id.into(),
            codec,
            private_mode,
        }
    }

    fn send(&self, completed: u64, total: u64, message: Option<String>) {
        if let Some(updates) = &self.updates {
            let _ = updates.send(JobProgressUpdate {
                job_id: self.job_id.clone(),
                stage_id: "final-encode".into(),
                phase: "final_encode".into(),
                completed,
                total,
                message: message.filter(|_| !self.private_mode),
            });
        }
    }

    fn encoding(&self, completed: u64, total: u64) {
        let message = format!("finalizing {}", self.codec.codec_name());
        self.send(completed, total, Some(message));
    }

    /// The last percent belongs to the check that follows the encoding.
    fn encoded_limit(total: u64) -> u64 {
        total - total.div_ceil(100)
    }

    fn checking(&self, total_ms: u64) {
        let total = total_ms.max(1);
        let message = "checking the finished video".into();
        self.send(Self::encoded_limit(total), total, Some(message));
    }

    /// Reads FFmpeg's `-progress` output until the process closes it.
    async fn follow(self, output: impl tokio::io::AsyncRead + Unpin, total_ms: u64) {
        let total = total_ms.max(1);
        let mut last = 0;
        let mut lines = tokio::io::BufReader::new(output).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let Some(microseconds) = line
                .strip_prefix("out_time_us=")
                .and_then(|value| value.trim().parse::<u64>().ok())
            else {
                continue;
            };
            let completed = (microseconds / 1000).min(Self::encoded_limit(total));
            if completed > last {
                last = completed;
                self.encoding(completed, total);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn publish_encoded_outputs(
    lease: gpu::GpuLease,
    directory: &Path,
    workspace: &Path,
    video: &ValidatedArtifact,
    engine_id: Option<&str>,
    source_media: &Path,
    subtitle_stem: &str,
    clip_range: Option<hinomo_core::domain::ClipRange>,
    streams: Option<SourceStreams>,
    require_audio: bool,
    private_mode: bool,
    final_encode: &FinalEncodeConfig,
    original_subtitles: Option<&SubtitleTrack>,
    subtitles: Option<&SubtitleTrack>,
    subtitle_options: Option<&SubtitleOutputOptions>,
    report: &EncodeProgress,
    cancel: &CancellationToken,
) -> Result<Vec<OutputArtifact>, SchedulerError> {
    if cancel.is_cancelled() {
        return Err(SchedulerError::Cancelled);
    }
    let streams = match streams {
        Some(streams) => streams,
        None => source_streams(&final_encode.media_tools, source_media, clip_range, cancel).await?,
    };
    let mut subtitle_artifacts = Vec::new();
    let mut temp_mux_srt: Option<PathBuf> = None;
    let mut mux_subtitle_path: Option<PathBuf> = None;
    let mut mux_subtitle_lang: Option<String> = None;

    if let Some(track) = subtitles {
        match subtitle_options {
            Some(opts) => {
                if opts.write_srt || opts.dual_subtitles {
                    match write_configured_subtitles(
                        directory,
                        subtitle_stem,
                        original_subtitles,
                        track,
                        opts,
                    ) {
                        Ok(written) => {
                            if opts.soft_mux && opts.write_srt {
                                if let Some(primary) = written.first() {
                                    mux_subtitle_path = Some(primary.path.clone());
                                    mux_subtitle_lang = Some(effective_subtitle_lang(track, opts));
                                }
                            }
                            subtitle_artifacts = written;
                        }
                        Err(error) => return Err(error),
                    }
                }
                if opts.soft_mux && mux_subtitle_path.is_none() {
                    let temp_path = workspace.join(format!("soft-mux-{}.srt", Uuid::new_v4()));
                    if let Err(error) = write_srt_file_new(&temp_path, track) {
                        for artifact in &subtitle_artifacts {
                            let _ = fs::remove_file(&artifact.path);
                        }
                        return Err(error);
                    }
                    mux_subtitle_lang = Some(effective_subtitle_lang(track, opts));
                    mux_subtitle_path = Some(temp_path.clone());
                    temp_mux_srt = Some(temp_path);
                }
            }
            None => {
                subtitle_artifacts = publish_outputs(
                    directory,
                    subtitle_stem,
                    None,
                    original_subtitles,
                    Some(track),
                    None,
                )?;
            }
        }
    }

    let destination = directory.join(format!(
        "video-{}.{}",
        Uuid::new_v4(),
        final_encode.codec.file_extension()
    ));
    let command = match final_video_command(
        video,
        engine_id,
        source_media,
        clip_range,
        mux_subtitle_path.as_deref(),
        mux_subtitle_lang.as_deref(),
        &destination,
        final_encode,
        streams.audio_copy,
    )
    .await
    {
        Ok(command) => command,
        Err(_) => {
            if let Some(temp) = &temp_mux_srt {
                let _ = fs::remove_file(temp);
            }
            for artifact in &subtitle_artifacts {
                let _ = fs::remove_file(&artifact.path);
            }
            return Err(SchedulerError::StageFailed);
        }
    };
    let mut child = match crate::background_command(&command.program)
        .args(["-progress", "pipe:1", "-stats_period", "0.5"])
        .args(&command.args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
    {
        Ok(child) => child,
        Err(error) => {
            if let Some(temp) = &temp_mux_srt {
                let _ = fs::remove_file(temp);
            }
            for artifact in &subtitle_artifacts {
                let _ = fs::remove_file(&artifact.path);
            }
            return Err(error.into());
        }
    };
    let stdout = child.stdout.take().expect("piped FFmpeg progress");
    let mut progress = tokio::spawn(report.clone().follow(stdout, streams.duration_ms.1));
    let stderr = child.stderr.take().expect("piped FFmpeg stderr");
    let mut reader = tokio::spawn(crate::supervisor::drain_stderr(
        stderr,
        if private_mode { 0 } else { 16 * 1024 },
    ));
    let status = lease.wait_encoder(&mut child, workspace, cancel).await;
    // No encoding update may arrive after the final state.
    if tokio::time::timeout(std::time::Duration::from_secs(2), &mut progress)
        .await
        .is_err()
    {
        progress.abort();
    }
    let stderr = match tokio::time::timeout(std::time::Duration::from_secs(2), &mut reader).await {
        Ok(Ok((tail, _))) => tail,
        _ => {
            reader.abort();
            Vec::new()
        }
    };
    if matches!(status, Err(SchedulerError::GpuUnavailable)) {
        return Err(SchedulerError::GpuUnavailable);
    }
    if let Some(temp) = &temp_mux_srt {
        let _ = fs::remove_file(temp);
    }
    let status = status.inspect_err(|_| {
        let _ = fs::remove_file(&destination);
        for artifact in &subtitle_artifacts {
            let _ = fs::remove_file(&artifact.path);
        }
    })?;
    if !status.success() {
        let _ = fs::remove_file(&destination);
        for artifact in &subtitle_artifacts {
            let _ = fs::remove_file(&artifact.path);
        }
        let mut detail = status.to_string();
        if !private_mode {
            let summary = ffmpeg_error_summary(&stderr);
            if !summary.is_empty() {
                detail.push_str(" - ");
                detail.push_str(&summary);
            }
        }
        let error = SchedulerError::FinalOutputFailed(detail);
        if !private_mode {
            eprintln!("{error}");
        }
        return Err(error);
    }
    let expectation = ArtifactExpectation {
        video_codec: Some(final_encode.codec.codec_name().into()),
        duration_ms: Some(streams.duration_ms),
        audio_codecs: Some(streams.output_audio_codecs),
        ..Default::default()
    };
    report.checking(streams.duration_ms.1);
    // The encoder has ended, so the next job can use the GPU during the check.
    let _slot = check_slot(cancel).await;
    drop(lease);
    let verified = async {
        let output = ValidatedArtifact::from_existing(directory, &destination)?;
        output
            .verify_video(
                &final_encode.media_tools,
                &expectation,
                std::time::Duration::from_secs(5),
                cancel,
            )
            .await
    }
    .await;
    if cancel.is_cancelled()
        || !verified.is_ok_and(|info| {
            info.require_audio(require_audio).is_ok()
                && (mux_subtitle_path.is_none() || !info.subtitle_codecs.is_empty())
        })
    {
        let _ = fs::remove_file(&destination);
        for artifact in &subtitle_artifacts {
            let _ = fs::remove_file(&artifact.path);
        }
        if cancel.is_cancelled() {
            return Err(SchedulerError::Cancelled);
        }
        return Err(SchedulerError::StageFailed);
    }
    let mut outputs = vec![OutputArtifact {
        kind: OutputArtifactKind::Video,
        path: destination,
    }];
    outputs.append(&mut subtitle_artifacts);
    Ok(outputs)
}

#[cfg(test)]
mod tests;
