use async_trait::async_trait;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use hinomo_core::{
    domain::{ClipRange, OutputArtifact, PreviewSample, PrivateMode, SourceMedia, Stage},
    job::JobState,
};
use hinomo_media::{MediaInfo, MediaTools, NvencCodec};
use hinomo_runtime::{
    catalog::{EngineCatalog, ResourceKind},
    installer::{
        EngineInstallStatus, EngineInstaller, GithubUvProvider, InstallPhase, InstallProgress,
        UvProvider,
    },
    persistence::SqliteStore,
    pipeline::{
        build_watermark_lama_job, PreviewSampleRequest, WatermarkLamaJobSpec, WatermarkLamaParams,
        WATERMARK_LAMA_ENGINE_ID,
    },
    scheduler::{FinalEncodeConfig, JobProgressUpdate, NoCompletionHook, Scheduler, SubmitOptions},
    supervisor::{EngineCommand, GpuMonitor, NvidiaSmi, Supervisor, SupervisorConfig},
    translate::{
        TranslateError, TranslationRequest, TranslationResponse, TranslationService,
        TranslationTransport,
    },
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    env, fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

struct DisabledTranslationTransport;

#[async_trait]
impl TranslationTransport for DisabledTranslationTransport {
    async fn complete(
        &self,
        _request: TranslationRequest<'_>,
    ) -> Result<TranslationResponse, TranslateError> {
        Err(TranslateError::Transport)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ProbeMediaResponse {
    pub path: PathBuf,
    pub media_info: MediaInfo,
    pub preview_frame_data_url: String,
    pub preview_timestamp_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct FrameResponse {
    pub timestamp_ms: u64,
    pub data_url: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct EngineCatalogItem {
    pub id: String,
    pub stage: Stage,
    pub display_name: String,
    pub license: String,
    pub non_commercial: bool,
    pub byob: bool,
    pub resource_kind: ResourceKind,
    pub min_vram_mb: u64,
    pub entrypoint: Option<String>,
    pub installable: bool,
    pub installed: bool,
    pub disk_bytes: u64,
    pub venv_path: Option<PathBuf>,
    pub byob_path: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EngineInstallProgressEvent {
    pub engine_id: String,
    pub phase: InstallPhase,
    pub message: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ClipRangeInput {
    pub start_ms: u64,
    pub end_ms: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PreviewSampleInput {
    pub source_path: PathBuf,
    pub start_ms: u64,
    pub end_ms: u64,
    pub mask_regions: Vec<[f64; 4]>,
    #[serde(default = "default_crop_padding")]
    pub crop_padding: u32,
    #[serde(default)]
    pub dry_run_inpaint: bool,
    #[serde(default)]
    pub private_mode: bool,
    #[serde(default = "default_frame_samples")]
    pub frame_samples: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct PreviewFramePairDto {
    pub timestamp_ms: u64,
    pub before_data_url: String,
    pub after_data_url: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PreviewSampleResponse {
    pub start_ms: u64,
    pub end_ms: u64,
    pub width: u32,
    pub height: u32,
    pub frames: Vec<PreviewFramePairDto>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SubmitJobInput {
    pub source_path: PathBuf,
    pub output_directory: PathBuf,
    pub clip_range: Option<ClipRangeInput>,
    pub mask_regions: Vec<[f64; 4]>,
    #[serde(default = "default_crop_padding")]
    pub crop_padding: u32,
    #[serde(default)]
    pub codec: NvencCodec,
    #[serde(default)]
    pub private_mode: bool,
    #[serde(default)]
    pub dry_run_inpaint: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct JobSummary {
    pub id: String,
    pub source_media: String,
    pub output_directory: PathBuf,
    pub state: String,
    pub phase: String,
    pub completed: u64,
    pub total: u64,
    pub message: Option<String>,
    pub outputs: Vec<OutputArtifact>,
    pub private_mode: bool,
    pub codec: Option<NvencCodec>,
    pub failure: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct JobProgressEvent {
    pub job_id: String,
    pub state: String,
    pub phase: String,
    pub completed: u64,
    pub total: u64,
    pub message: Option<String>,
    pub outputs: Vec<OutputArtifact>,
    pub failure: Option<String>,
    pub private_mode: bool,
}

fn default_crop_padding() -> u32 {
    64
}

fn default_frame_samples() -> usize {
    3
}

fn png_data_url(bytes: &[u8]) -> String {
    format!("data:image/png;base64,{}", BASE64.encode(bytes))
}

fn state_label(state: JobState) -> &'static str {
    match state {
        JobState::Queued => "queued",
        JobState::Running => "running",
        JobState::Completed => "completed",
        JobState::Failed => "failed",
        JobState::Cancelled => "cancelled",
    }
}

pub fn resolve_data_dir() -> PathBuf {
    if let Some(override_dir) = env::var_os("HINOMO_DATA_DIR") {
        if !override_dir.is_empty() {
            return PathBuf::from(override_dir);
        }
    }
    #[cfg(windows)]
    if let Some(local_app_data) = env::var_os("LOCALAPPDATA") {
        return PathBuf::from(local_app_data).join("HinomoStudio");
    }
    #[cfg(not(windows))]
    {
        if let Some(xdg) = env::var_os("XDG_DATA_HOME") {
            return PathBuf::from(xdg).join("hinomo-studio");
        }
        if let Some(home) = env::var_os("HOME") {
            return PathBuf::from(home).join(".local/share/hinomo-studio");
        }
    }
    env::temp_dir().join("hinomo-studio")
}

pub fn resolve_engines_dir() -> PathBuf {
    if let Some(override_dir) = env::var_os("HINOMO_ENGINES_DIR") {
        if !override_dir.is_empty() {
            return PathBuf::from(override_dir);
        }
    }
    let mut candidates = Vec::new();
    if let Ok(cwd) = env::current_dir() {
        candidates.push(cwd.join("engines"));
        candidates.push(cwd.join("../../engines"));
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("engines"));
            candidates.push(dir.join("../engines"));
            candidates.push(dir.join("../../engines"));
            candidates.push(dir.join("../../../engines"));
        }
    }
    candidates.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../engines"));
    for candidate in candidates {
        if candidate
            .join("watermark-lama")
            .join("entrypoint.py")
            .is_file()
        {
            return candidate.canonicalize().unwrap_or(candidate);
        }
    }
    PathBuf::from("engines")
}

struct ActiveJob {
    summary: JobSummary,
    cancel: Option<CancellationToken>,
}

pub struct AppRuntime {
    engines_dir: PathBuf,
    catalog: EngineCatalog,
    installer: Arc<EngineInstaller>,
    sqlite: Arc<SqliteStore>,
    scheduler: Scheduler,
    media_tools: MediaTools,
    jobs: Arc<Mutex<HashMap<String, ActiveJob>>>,
    engine_command_override: Option<EngineCommand>,
}

impl AppRuntime {
    pub fn initialize_default() -> Result<Self, String> {
        let data_dir = resolve_data_dir();
        let engines_dir = resolve_engines_dir();
        let uv_provider: Arc<dyn UvProvider> =
            Arc::new(GithubUvProvider::new().map_err(|error| error.to_string())?);
        Self::new(
            data_dir,
            engines_dir,
            Arc::new(NvidiaSmi::default()),
            uv_provider,
            MediaTools::default(),
            None,
        )
    }

    pub fn new(
        data_dir: PathBuf,
        engines_dir: PathBuf,
        gpu_monitor: Arc<dyn GpuMonitor>,
        uv_provider: Arc<dyn UvProvider>,
        media_tools: MediaTools,
        engine_command_override: Option<EngineCommand>,
    ) -> Result<Self, String> {
        fs::create_dir_all(&data_dir).map_err(|error| error.to_string())?;
        let catalog = EngineCatalog::builtin().map_err(|error| error.to_string())?;
        let installer_catalog = EngineCatalog::builtin().map_err(|error| error.to_string())?;
        let installer = Arc::new(EngineInstaller::new(
            data_dir.join("engines-env"),
            &engines_dir,
            installer_catalog,
            uv_provider,
        ));
        let sqlite = Arc::new(
            SqliteStore::open(&data_dir.join("hinomo.sqlite"))
                .map_err(|error| error.to_string())?,
        );
        let work_root = data_dir.join("work");
        let private_root = data_dir.join("private");
        let supervisor = Supervisor::new(gpu_monitor, SupervisorConfig::default());
        let translation = TranslationService::new(
            Arc::new(DisabledTranslationTransport),
            Duration::from_secs(30),
        );
        let scheduler = Scheduler::new(
            supervisor,
            translation,
            sqlite.clone(),
            &work_root,
            &private_root,
            Arc::new(NoCompletionHook),
        )
        .map_err(|error| error.to_string())?;

        Ok(Self {
            engines_dir,
            catalog,
            installer,
            sqlite,
            scheduler,
            media_tools,
            jobs: Arc::new(Mutex::new(HashMap::new())),
            engine_command_override,
        })
    }

    fn resolve_lama_command(&self) -> Result<EngineCommand, String> {
        if let Some(command) = &self.engine_command_override {
            return Ok(command.clone());
        }
        self.installer
            .resolve_engine_command(WATERMARK_LAMA_ENGINE_ID)
            .map_err(|error| error.to_string())
    }

    pub async fn probe_media(&self, path: PathBuf) -> Result<ProbeMediaResponse, String> {
        let tools = self.media_tools.clone();
        tokio::task::spawn_blocking(move || {
            let media_info = tools.probe(&path).map_err(|error| error.to_string())?;
            let duration_ms = (media_info.duration_seconds * 1000.0).floor() as u64;
            let preview_timestamp_ms = (duration_ms / 2).min(1000);
            let png = tools
                .extract_frame_png(&path, preview_timestamp_ms)
                .map_err(|error| error.to_string())?;
            Ok(ProbeMediaResponse {
                path,
                media_info,
                preview_frame_data_url: png_data_url(&png),
                preview_timestamp_ms,
            })
        })
        .await
        .map_err(|_| "media probe task failed".to_string())?
    }

    pub async fn extract_preview_frame(
        &self,
        path: PathBuf,
        timestamp_ms: u64,
    ) -> Result<FrameResponse, String> {
        let tools = self.media_tools.clone();
        tokio::task::spawn_blocking(move || {
            let png = tools
                .extract_frame_png(&path, timestamp_ms)
                .map_err(|error| error.to_string())?;
            Ok(FrameResponse {
                timestamp_ms,
                data_url: png_data_url(&png),
            })
        })
        .await
        .map_err(|_| "frame extraction task failed".to_string())?
    }

    pub fn list_engines(&self) -> Result<Vec<EngineCatalogItem>, String> {
        let mut items = Vec::with_capacity(self.catalog.entries().len());
        for entry in self.catalog.entries() {
            let status = self
                .installer
                .status(&entry.id)
                .map_err(|error| error.to_string())?;
            let installable = !entry.byob
                && self
                    .engines_dir
                    .join(&entry.id)
                    .join("pyproject.toml")
                    .is_file();
            items.push(EngineCatalogItem {
                id: entry.id.clone(),
                stage: entry.stage,
                display_name: entry.display_name.clone(),
                license: entry.license.clone(),
                non_commercial: entry.non_commercial,
                byob: entry.byob,
                resource_kind: entry.resource_kind,
                min_vram_mb: entry.min_vram_mb,
                entrypoint: entry.entrypoint.clone(),
                installable,
                installed: status.installed,
                disk_bytes: status.disk_bytes,
                venv_path: status.venv_path,
                byob_path: status.byob_path,
            });
        }
        Ok(items)
    }

    pub async fn install_engine(
        &self,
        engine_id: String,
        accepted_license: bool,
        mut on_progress: impl FnMut(InstallProgress) + Send,
    ) -> Result<EngineInstallStatus, String> {
        self.installer
            .install(&engine_id, accepted_license, &mut on_progress)
            .await
            .map_err(|error| error.to_string())
    }

    pub fn uninstall_engine(&self, engine_id: &str) -> Result<(), String> {
        self.installer
            .uninstall(engine_id)
            .map_err(|error| error.to_string())
    }

    pub fn register_byob_engine(
        &self,
        engine_id: &str,
        sdk_path: &Path,
        accepted_license: bool,
    ) -> Result<EngineInstallStatus, String> {
        self.installer
            .register_byob_path(engine_id, sdk_path, accepted_license)
            .map_err(|error| error.to_string())
    }

    pub async fn run_preview_sample(
        &self,
        input: PreviewSampleInput,
    ) -> Result<PreviewSampleResponse, String> {
        let source_media =
            SourceMedia::new(input.source_path).map_err(|error| error.to_string())?;
        let range =
            ClipRange::new(input.start_ms, input.end_ms).map_err(|error| error.to_string())?;
        let sample = PreviewSample::new(range).map_err(|error| error.to_string())?;
        let command = self.resolve_lama_command()?;
        let result = self
            .scheduler
            .run_preview_sample(
                &self.media_tools,
                PreviewSampleRequest {
                    source_media,
                    sample,
                    engine_command: command,
                    params: WatermarkLamaParams {
                        mask_regions: input.mask_regions,
                        crop_padding: input.crop_padding,
                        dry_run_inpaint: input.dry_run_inpaint,
                    },
                    private_mode: PrivateMode(input.private_mode),
                    frame_samples: input.frame_samples,
                },
                CancellationToken::new(),
            )
            .await
            .map_err(|error| error.to_string())?;
        Ok(PreviewSampleResponse {
            start_ms: result.start_ms,
            end_ms: result.end_ms,
            width: result.width,
            height: result.height,
            frames: result
                .frames
                .into_iter()
                .map(|pair| PreviewFramePairDto {
                    timestamp_ms: pair.timestamp_ms,
                    before_data_url: png_data_url(&pair.before_png),
                    after_data_url: png_data_url(&pair.after_png),
                })
                .collect(),
        })
    }

    pub fn submit_job<F>(&self, input: SubmitJobInput, on_event: F) -> Result<JobSummary, String>
    where
        F: Fn(JobProgressEvent) + Send + Sync + 'static,
    {
        let job_id = format!("job-{}", Uuid::new_v4());
        let source_media =
            SourceMedia::new(&input.source_path).map_err(|error| error.to_string())?;
        let clip_range = input
            .clip_range
            .map(|range| ClipRange::new(range.start_ms, range.end_ms))
            .transpose()
            .map_err(|error| error.to_string())?;
        let command = self.resolve_lama_command()?;
        let params = WatermarkLamaParams {
            mask_regions: input.mask_regions,
            crop_padding: input.crop_padding,
            dry_run_inpaint: input.dry_run_inpaint,
        };
        let request = build_watermark_lama_job(WatermarkLamaJobSpec {
            job_id: job_id.clone(),
            source_media,
            clip_range,
            output_directory: input.output_directory.clone(),
            private_mode: PrivateMode(input.private_mode),
            engine_command: command,
            params,
            priority: 0,
        })
        .map_err(|error| error.to_string())?;

        let tauri_handle;
        let _rt_guard = match tokio::runtime::Handle::try_current() {
            Ok(_) => None,
            Err(_) => {
                tauri_handle = tauri::async_runtime::handle();
                Some(tauri_handle.inner().enter())
            }
        };

        let (progress_tx, mut progress_rx) = mpsc::unbounded_channel::<JobProgressUpdate>();
        let handle = self.scheduler.submit_with_options(
            request,
            SubmitOptions {
                final_encode: Some(FinalEncodeConfig {
                    codec: input.codec,
                    media_tools: self.media_tools.clone(),
                }),
                progress: Some(progress_tx),
            },
        );

        let initial_summary = JobSummary {
            id: job_id.clone(),
            source_media: if input.private_mode {
                "[private]".into()
            } else {
                input.source_path.to_string_lossy().into_owned()
            },
            output_directory: input.output_directory,
            state: "running".into(),
            phase: "queued".into(),
            completed: 0,
            total: 1,
            message: None,
            outputs: Vec::new(),
            private_mode: input.private_mode,
            codec: Some(input.codec),
            failure: None,
        };

        let cancel_token = handle.cancel_token();
        {
            let mut guard = self
                .jobs
                .lock()
                .map_err(|_| "job registry lock poisoned".to_string())?;
            guard.insert(
                job_id.clone(),
                ActiveJob {
                    summary: initial_summary.clone(),
                    cancel: Some(cancel_token),
                },
            );
        }

        let jobs_ref = self.jobs.clone();
        let emitter = Arc::new(on_event);
        let emitter_progress = emitter.clone();
        let progress_job_id = job_id.clone();
        let private_mode = input.private_mode;
        let progress_handle = tokio::spawn(async move {
            while let Some(update) = progress_rx.recv().await {
                if let Ok(mut guard) = jobs_ref.lock() {
                    if let Some(entry) = guard.get_mut(&progress_job_id) {
                        entry.summary.phase = update.phase.clone();
                        entry.summary.completed = update.completed;
                        entry.summary.total = update.total;
                        entry.summary.message = update.message.clone();
                    }
                }
                emitter_progress(JobProgressEvent {
                    job_id: update.job_id,
                    state: "running".into(),
                    phase: update.phase,
                    completed: update.completed,
                    total: update.total,
                    message: update.message,
                    outputs: Vec::new(),
                    failure: None,
                    private_mode,
                });
            }
        });

        let jobs_finish = self.jobs.clone();
        let finish_job_id = job_id.clone();
        tokio::spawn(async move {
            let outcome = handle.wait().await;
            let _ = progress_handle.await;
            let event = match outcome {
                Ok(result) => {
                    let state = state_label(result.state).to_string();
                    let event = JobProgressEvent {
                        job_id: finish_job_id.clone(),
                        state: state.clone(),
                        phase: state.clone(),
                        completed: 1,
                        total: 1,
                        message: None,
                        outputs: result.outputs.clone(),
                        failure: result.failure.clone(),
                        private_mode,
                    };
                    if let Ok(mut guard) = jobs_finish.lock() {
                        if let Some(entry) = guard.get_mut(&finish_job_id) {
                            entry.summary.state = state;
                            entry.summary.phase = event.phase.clone();
                            entry.summary.completed = 1;
                            entry.summary.total = 1;
                            entry.summary.outputs = result.outputs;
                            entry.summary.failure = result.failure;
                            entry.cancel = None;
                        }
                    }
                    event
                }
                Err(error) => {
                    let message = if private_mode {
                        "Job failed in Private Mode".to_string()
                    } else {
                        error.to_string()
                    };
                    let event = JobProgressEvent {
                        job_id: finish_job_id.clone(),
                        state: "failed".into(),
                        phase: "failed".into(),
                        completed: 0,
                        total: 1,
                        message: None,
                        outputs: Vec::new(),
                        failure: Some(message.clone()),
                        private_mode,
                    };
                    if let Ok(mut guard) = jobs_finish.lock() {
                        if let Some(entry) = guard.get_mut(&finish_job_id) {
                            entry.summary.state = "failed".into();
                            entry.summary.phase = "failed".into();
                            entry.summary.failure = Some(message);
                            entry.cancel = None;
                        }
                    }
                    event
                }
            };
            emitter(event);
        });

        Ok(initial_summary)
    }

    pub fn cancel_job(&self, job_id: &str) -> Result<bool, String> {
        let guard = self
            .jobs
            .lock()
            .map_err(|_| "job registry lock poisoned".to_string())?;
        if let Some(entry) = guard.get(job_id) {
            if let Some(token) = &entry.cancel {
                token.cancel();
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn list_jobs(&self) -> Result<Vec<JobSummary>, String> {
        let mut combined = Vec::new();
        let mut seen = HashSet::new();
        {
            let guard = self
                .jobs
                .lock()
                .map_err(|_| "job registry lock poisoned".to_string())?;
            for entry in guard.values() {
                seen.insert(entry.summary.id.clone());
                combined.push(entry.summary.clone());
            }
        }
        for stored in self.sqlite.list_jobs().map_err(|error| error.to_string())? {
            if seen.insert(stored.id.clone()) {
                combined.push(JobSummary {
                    id: stored.id,
                    source_media: stored.source_media.to_string_lossy().into_owned(),
                    output_directory: stored.output_directory,
                    state: stored.state.clone(),
                    phase: stored.state,
                    completed: 1,
                    total: 1,
                    message: None,
                    outputs: stored.outputs,
                    private_mode: stored.private_mode,
                    codec: None,
                    failure: None,
                });
            }
        }
        Ok(combined)
    }

    pub fn sqlite_job_count(&self) -> Result<usize, String> {
        self.sqlite.job_count().map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hinomo_runtime::{installer::InstallerError, supervisor::RecoveryError};

    struct ReadyGpu;
    #[async_trait]
    impl GpuMonitor for ReadyGpu {
        async fn available_vram_mb(&self) -> Result<u64, RecoveryError> {
            Ok(16384)
        }
    }

    struct StubUv;
    #[async_trait]
    impl UvProvider for StubUv {
        fn find_on_path(&self) -> Option<PathBuf> {
            None
        }
        async fn download(&self, _destination: &Path) -> Result<(), InstallerError> {
            Err(InstallerError::Download("offline test stub".into()))
        }
    }

    fn test_engines_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../engines")
            .canonicalize()
            .unwrap()
    }

    #[tokio::test]
    async fn lists_thirteen_engines_and_registers_byob_sdk() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = AppRuntime::new(
            dir.path().join("data"),
            test_engines_dir(),
            Arc::new(ReadyGpu),
            Arc::new(StubUv),
            MediaTools::default(),
            None,
        )
        .unwrap();

        let engines = runtime.list_engines().unwrap();
        assert_eq!(engines.len(), 13);
        let lama = engines
            .iter()
            .find(|item| item.id == "watermark-lama")
            .unwrap();
        assert!(lama.installable);
        assert!(!lama.installed);
        let byob = engines
            .iter()
            .find(|item| item.id == "upscale-rtx-byob")
            .unwrap();
        assert!(byob.byob);
        assert!(!byob.installed);

        let sdk = dir.path().join("rtx-sdk");
        fs::create_dir(&sdk).unwrap();
        fs::write(sdk.join("nvVideoEffects.dll"), b"stub").unwrap();
        assert!(runtime
            .register_byob_engine("upscale-rtx-byob", &sdk, false)
            .is_err());
        let status = runtime
            .register_byob_engine("upscale-rtx-byob", &sdk, true)
            .unwrap();
        assert!(status.installed);
        assert!(status.byob_path.is_some());

        runtime.uninstall_engine("upscale-rtx-byob").unwrap();
        let engines_after = runtime.list_engines().unwrap();
        assert!(
            !engines_after
                .iter()
                .find(|item| item.id == "upscale-rtx-byob")
                .unwrap()
                .installed
        );
    }

    #[tokio::test]
    async fn probe_and_frame_extraction_return_png_data_url_without_disk_cache() {
        if std::process::Command::new("ffmpeg")
            .arg("-version")
            .output()
            .is_err()
        {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("sample.mp4");
        let generated = std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-nostdin",
                "-n",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=160x120:rate=24",
                "-t",
                "2",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&source)
            .output()
            .unwrap();
        assert!(generated.status.success());

        let runtime = AppRuntime::new(
            dir.path().join("data"),
            test_engines_dir(),
            Arc::new(ReadyGpu),
            Arc::new(StubUv),
            MediaTools::default(),
            None,
        )
        .unwrap();

        let probed = runtime.probe_media(source.clone()).await.unwrap();
        assert_eq!(
            (probed.media_info.width, probed.media_info.height),
            (160, 120)
        );
        assert!(probed
            .preview_frame_data_url
            .starts_with("data:image/png;base64,"));

        let frame = runtime.extract_preview_frame(source, 500).await.unwrap();
        assert_eq!(frame.timestamp_ms, 500);
        assert!(frame.data_url.starts_with("data:image/png;base64,"));
        assert_eq!(runtime.sqlite_job_count().unwrap(), 0);
    }

    fn python_for_tests() -> PathBuf {
        env::var_os("HINOMO_PYTHON")
            .map(PathBuf::from)
            .unwrap_or_else(|| "python".into())
    }

    fn lama_deps_available() -> bool {
        let py_ok = std::process::Command::new(python_for_tests())
            .args(["-c", "import av, cv2, numpy"])
            .output()
            .is_ok_and(|output| output.status.success());
        let ff_ok = std::process::Command::new("ffmpeg")
            .arg("-version")
            .output()
            .is_ok_and(|output| output.status.success());
        py_ok && ff_ok
    }

    fn make_test_video(path: &Path, seconds: u32) {
        let output = std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-nostdin",
                "-n",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=160x120:rate=24",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:sample_rate=48000",
                "-t",
                &seconds.to_string(),
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
            ])
            .arg(path)
            .output()
            .unwrap();
        assert!(output.status.success());
    }

    #[tokio::test]
    async fn major_1_cancel_job_terminates_engine_and_reports_cancelled_with_zero_outputs() {
        if !lama_deps_available() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("long.mp4");
        let output_dir = dir.path().join("outputs");
        fs::create_dir(&output_dir).unwrap();
        make_test_video(&source, 30);

        let engines_dir = test_engines_dir();
        let lama_cmd = EngineCommand {
            program: python_for_tests(),
            args: vec![engines_dir
                .join("watermark-lama")
                .join("entrypoint.py")
                .into_os_string()],
        };
        let runtime = AppRuntime::new(
            dir.path().join("data"),
            engines_dir,
            Arc::new(ReadyGpu),
            Arc::new(StubUv),
            MediaTools::default(),
            Some(lama_cmd),
        )
        .unwrap();

        let (tx, mut rx) = mpsc::unbounded_channel();
        let submitted = runtime
            .submit_job(
                SubmitJobInput {
                    source_path: source,
                    output_directory: output_dir.clone(),
                    clip_range: None,
                    mask_regions: vec![[0.5, 0.5, 0.3, 0.2]],
                    crop_padding: 16,
                    codec: NvencCodec::Hevc,
                    private_mode: false,
                    dry_run_inpaint: true,
                },
                move |event| {
                    let _ = tx.send(event);
                },
            )
            .unwrap();

        // Wait until the engine has started reporting progress, then cancel via AppRuntime::cancel_job.
        let mut events = Vec::new();
        let mut cancelled_sent = false;
        while let Some(event) = tokio::time::timeout(Duration::from_secs(60), rx.recv())
            .await
            .expect("timed out waiting for job events")
        {
            let is_terminal = event.state != "running";
            if !cancelled_sent && event.state == "running" && event.completed > 0 {
                assert!(runtime.cancel_job(&submitted.id).unwrap());
                cancelled_sent = true;
            }
            events.push(event);
            if is_terminal {
                break;
            }
        }
        assert!(cancelled_sent, "job finished before cancel could be issued");

        // Ensure no late "running" event arrives after terminal event.
        assert!(
            tokio::time::timeout(Duration::from_millis(200), rx.recv())
                .await
                .is_ok_and(|next| next.is_none()),
            "expected event channel to close cleanly after terminal event"
        );

        let last = events.last().unwrap();
        assert_eq!(last.state, "cancelled", "expected cancelled, got {last:?}");
        assert!(last.outputs.is_empty());
        assert_eq!(fs::read_dir(&output_dir).unwrap().count(), 0);

        let listed = runtime.list_jobs().unwrap();
        let summary = listed.iter().find(|job| job.id == submitted.id).unwrap();
        assert_eq!(summary.state, "cancelled");
        assert!(summary.outputs.is_empty());
    }

    #[tokio::test]
    async fn major_3_progress_events_drain_before_terminal_state_and_never_revert() {
        if !lama_deps_available() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("short.mp4");
        let output_dir = dir.path().join("outputs");
        fs::create_dir(&output_dir).unwrap();
        make_test_video(&source, 2);

        let engines_dir = test_engines_dir();
        let lama_cmd = EngineCommand {
            program: python_for_tests(),
            args: vec![engines_dir
                .join("watermark-lama")
                .join("entrypoint.py")
                .into_os_string()],
        };
        let runtime = AppRuntime::new(
            dir.path().join("data"),
            engines_dir,
            Arc::new(ReadyGpu),
            Arc::new(StubUv),
            MediaTools::default(),
            Some(lama_cmd),
        )
        .unwrap();

        let (tx, mut rx) = mpsc::unbounded_channel();
        let submitted = runtime
            .submit_job(
                SubmitJobInput {
                    source_path: source,
                    output_directory: output_dir,
                    clip_range: Some(ClipRangeInput {
                        start_ms: 0,
                        end_ms: 1500,
                    }),
                    mask_regions: vec![[0.5, 0.5, 0.3, 0.2]],
                    crop_padding: 16,
                    codec: NvencCodec::Hevc,
                    private_mode: false,
                    dry_run_inpaint: true,
                },
                move |event| {
                    let _ = tx.send(event);
                },
            )
            .unwrap();

        let mut events = Vec::new();
        while let Some(event) = tokio::time::timeout(Duration::from_secs(60), rx.recv())
            .await
            .expect("timed out waiting for job completion")
        {
            events.push(event);
        }

        assert!(
            events.iter().any(|event| event.state == "running"),
            "expected at least one running progress event"
        );
        let terminal_index = events
            .iter()
            .position(|event| event.state != "running")
            .expect("expected a terminal event");
        assert_eq!(
            terminal_index,
            events.len() - 1,
            "terminal event must be strictly last with 0 trailing running events: {events:?}"
        );
        assert_eq!(events[terminal_index].state, "completed");
        assert_eq!(events[terminal_index].phase, "completed");
        assert_eq!(events[terminal_index].outputs.len(), 1);

        let listed = runtime.list_jobs().unwrap();
        let summary = listed.iter().find(|job| job.id == submitted.id).unwrap();
        assert_eq!(summary.state, "completed");
        assert_eq!(summary.phase, "completed");
        assert_eq!(summary.outputs.len(), 1);
    }
}
