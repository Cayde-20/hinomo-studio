use async_trait::async_trait;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use hinomo_core::{
    domain::{
        recommended_params, CheckpointMode, ClipRange, HardwareTier, OutputArtifact, PreviewSample,
        PrivateMode, SourceMedia, Stage, StageOrder, SubtitleOutputOptions, TermDictionary,
        TermEntry, TranslationLocation,
    },
    job::JobState,
};
use hinomo_media::{MediaInfo, MediaTools, NvencCodec};
use hinomo_runtime::{
    catalog::{EngineCatalog, ResourceKind},
    installer::{
        EngineInstallStatus, EngineInstaller, GithubUvProvider, InstallPhase, InstallProgress,
        UvProvider,
    },
    keyring::{MemorySecretStore, SecretStore},
    persistence::{SqliteStore, StoredTranslationProfile},
    pipeline::{
        attach_subtitle_pipeline, build_subtitle_only_job, build_video_pipeline_job,
        validate_mask_regions, MosaicKukkiriLtxParams, MosaicKukkiriParams, PreviewSampleRequest,
        PreviewStagesRequest, SttEngineParams, SubtitleJobSpec, UpscaleSeedVr2Params,
        UpscaleTspanParams, VideoPipelineJobSpec, VideoStageSpec, WatermarkDiffuEraserParams,
        WatermarkLamaParams, MOSAIC_KUKKIRI_KIYO_V4_ENGINE_ID, MOSAIC_KUKKIRI_LTX_ENGINE_ID,
        STT_KOTOBA_WHISPER_ENGINE_ID, STT_WHISPERX_ENGINE_ID, UPSCALE_FLASHVSR_PLUS_ENGINE_ID,
        UPSCALE_SEEDVR2_3B_ENGINE_ID, UPSCALE_SEEDVR2_7B_ENGINE_ID, UPSCALE_TSPAN_ENGINE_ID,
        WATERMARK_DIFFUERASER_ENGINE_ID, WATERMARK_LAMA_ENGINE_ID, WATERMARK_PROPAINTERX_ENGINE_ID,
    },
    power::{OsPowerExecutor, PowerAction, PowerExecutionPlan, PowerExecutor, PowerOutcome},
    scheduler::{
        FinalEncodeConfig, JobHandle, JobProgressUpdate, NoCompletionHook, Scheduler,
        SubmitOptions, SubtitleTranslationConfig,
    },
    supervisor::{
        detect_hardware_tier as runtime_detect_hardware_tier, EngineCommand, GpuMonitor, NvidiaSmi,
        Supervisor, SupervisorConfig,
    },
    translate::{
        OpenAiTransport, SessionApproval, TranslateError, TranslationEndpoint, TranslationRequest,
        TranslationResponse, TranslationService, TranslationTransport,
    },
};
use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap, HashSet},
    env, fs,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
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
    pub weights_ready: bool,
    pub weights_bytes: u64,
    pub weights_path: Option<String>,
    pub weights_note: String,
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
    pub hardware_tier: Option<HardwareTier>,
    #[serde(default)]
    pub stages: Vec<VideoStageInput>,
    pub source_path: PathBuf,
    pub start_ms: u64,
    pub end_ms: u64,
    #[serde(default)]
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

#[derive(Debug, Clone, Serialize)]
pub struct HardwareTierResponse {
    pub detected: bool,
    pub tier: HardwareTier,
    pub tier_key: String,
    pub tier_label: String,
    pub total_vram_mb: u64,
    pub available_vram_mb: u64,
    pub recommended_params: BTreeMap<String, serde_json::Map<String, serde_json::Value>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "stage", rename_all = "snake_case")]
pub enum VideoStageInput {
    WatermarkRemoval {
        #[serde(default)]
        keep_zones: Vec<[f64; 4]>,
        #[serde(default)]
        auto_detect: Option<serde_json::Value>,
        #[serde(default)]
        neighbor_length: Option<u32>,
        #[serde(default)]
        ref_stride: Option<u32>,
        #[serde(default)]
        subvideo_length: Option<u32>,
        #[serde(default)]
        raft_iter: Option<u32>,
        #[serde(default)]
        mask_dilation: Option<u32>,
        #[serde(default)]
        fp16: Option<bool>,
        #[serde(default = "default_lama_engine_id")]
        engine_id: String,
        #[serde(default)]
        mask_regions: Vec<[f64; 4]>,
        #[serde(default)]
        crop_padding: Option<u32>,
        #[serde(default)]
        chunk_frames: Option<u32>,
        #[serde(default)]
        max_img_size: Option<u32>,
        #[serde(default)]
        num_inference_steps: Option<u32>,
        #[serde(default)]
        model_path: Option<PathBuf>,
        #[serde(default)]
        dry_run_inpaint: bool,
    },
    MosaicRestoration {
        #[serde(default = "default_kukkiri_engine_id")]
        engine_id: String,
        #[serde(default)]
        model: Option<String>,
        #[serde(default)]
        sensitivity: Option<String>,
        #[serde(default)]
        staged_mode: Option<String>,
        #[serde(default)]
        staged_passes: Option<u32>,
        #[serde(default)]
        min_free_vram_mb: Option<u64>,
        #[serde(default)]
        skip_check: bool,
        #[serde(default)]
        dry_run_restore: bool,
    },
    Upscaling {
        #[serde(default)]
        mode: Option<String>,
        #[serde(default)]
        sparse_ratio: Option<f64>,
        #[serde(default)]
        local_range: Option<u32>,
        #[serde(default)]
        color_fix: Option<bool>,
        #[serde(default = "default_tspan_engine_id")]
        engine_id: String,
        #[serde(default)]
        scale: Option<u32>,
        #[serde(default)]
        tile_size: Option<u32>,
        #[serde(default)]
        tile_overlap: Option<u32>,
        #[serde(default)]
        precision: Option<String>,
        #[serde(default)]
        attention: Option<String>,
        #[serde(default)]
        color_correction: Option<String>,
        #[serde(default)]
        vae_encode_tile_size: Option<u32>,
        #[serde(default)]
        vae_decode_tile_size: Option<u32>,
        #[serde(default)]
        vae_overlap: Option<u32>,
        #[serde(default)]
        batch_size: Option<u32>,
        #[serde(default)]
        blocks_to_swap: Option<u32>,
        #[serde(default)]
        model_path: Option<PathBuf>,
        #[serde(default)]
        dry_run_upscale: bool,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TranslationProfileView {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub model: String,
    pub is_local: bool,
    pub has_credential: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SaveTranslationProfileInput {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    pub base_url: String,
    pub model: String,
    pub is_local: bool,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub clear_api_key: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TermDictionaryView {
    pub name: String,
    pub entries: Vec<TermEntry>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SaveTermDictionaryInput {
    pub name: String,
    pub entries: Vec<TermEntry>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SubtitleJobInput {
    pub stt_engine_id: String,
    #[serde(default = "default_source_language")]
    pub source_language: String,
    #[serde(default = "default_target_language")]
    pub target_language: String,
    #[serde(default)]
    pub dry_run_stt: bool,
    #[serde(default)]
    pub remote_profile_id: Option<String>,
    #[serde(default)]
    pub local_profile_id: Option<String>,
    #[serde(default)]
    pub local_only: bool,
    #[serde(default = "default_local_required_vram_mb")]
    pub local_required_vram_mb: u64,
    #[serde(default)]
    pub dictionary_name: Option<String>,
    #[serde(default = "default_true")]
    pub write_srt: bool,
    #[serde(default)]
    pub dual_subtitles: bool,
    #[serde(default)]
    pub soft_mux: bool,
    #[serde(default)]
    pub approve_private_remote: bool,
    pub approved_private_remote_origin: Option<String>,
    pub private_remote_approval_id: Option<String>,
    #[serde(default)]
    pub chunk_lines: Option<usize>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SubmitJobInput {
    #[serde(default)]
    pub checkpoint_mode: CheckpointMode,
    pub source_path: PathBuf,
    pub output_directory: PathBuf,
    pub clip_range: Option<ClipRangeInput>,
    #[serde(default)]
    pub stages: Vec<VideoStageInput>,
    #[serde(default)]
    pub hardware_tier: Option<HardwareTier>,
    #[serde(default)]
    pub mask_regions: Vec<[f64; 4]>,
    #[serde(default = "default_crop_padding")]
    pub crop_padding: u32,
    #[serde(default)]
    pub codec: NvencCodec,
    #[serde(default)]
    pub private_mode: bool,
    #[serde(default)]
    pub dry_run_inpaint: bool,
    #[serde(default)]
    pub subtitle: Option<SubtitleJobInput>,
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
    pub untranslated_count: usize,
    pub private_mode: bool,
    pub codec: Option<NvencCodec>,
    pub failure: Option<String>,
    pub stage_order: Vec<Stage>,
    pub completed_stages: Vec<Stage>,
    pub resumable: bool,
    pub run_generation: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct JobProgressEvent {
    pub job_id: String,
    pub stage_id: String,
    pub state: String,
    pub phase: String,
    pub completed: u64,
    pub total: u64,
    pub message: Option<String>,
    pub outputs: Vec<OutputArtifact>,
    pub untranslated_count: usize,
    pub failure: Option<String>,
    pub private_mode: bool,
    pub stage_order: Vec<Stage>,
    pub completed_stages: Vec<Stage>,
    pub resumable: bool,
    pub run_generation: u64,
}

fn default_source_language() -> String {
    "ja".to_owned()
}

fn default_target_language() -> String {
    "ko".to_owned()
}

fn default_local_required_vram_mb() -> u64 {
    2048
}

fn non_null_params(value: serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
    let serde_json::Value::Object(mut map) = value else {
        unreachable!()
    };
    map.retain(|_, v| !v.is_null());
    map
}
fn default_true() -> bool {
    true
}

fn default_lama_engine_id() -> String {
    WATERMARK_LAMA_ENGINE_ID.to_owned()
}

fn default_kukkiri_engine_id() -> String {
    MOSAIC_KUKKIRI_KIYO_V4_ENGINE_ID.to_owned()
}

fn default_tspan_engine_id() -> String {
    UPSCALE_TSPAN_ENGINE_ID.to_owned()
}

fn default_crop_padding() -> u32 {
    64
}

fn parse_nvenc_codec(name: Option<&str>) -> Option<NvencCodec> {
    match name? {
        "hevc" => Some(NvencCodec::Hevc),
        "av1" => Some(NvencCodec::Av1),
        "h264" => Some(NvencCodec::H264),
        _ => None,
    }
}

fn hardware_tier_key(tier: HardwareTier) -> &'static str {
    match tier {
        HardwareTier::Below8Gb => "tier_below_8gb",
        HardwareTier::Gb8 => "tier_8gb",
        HardwareTier::Gb12 => "tier_12gb",
        HardwareTier::Gb16 => "tier_16gb",
        HardwareTier::Gb24Plus => "tier_24gb_plus",
    }
}

fn hardware_tier_label(tier: HardwareTier) -> &'static str {
    match tier {
        HardwareTier::Below8Gb => "<8 GB",
        HardwareTier::Gb8 => "8 GB",
        HardwareTier::Gb12 => "12 GB",
        HardwareTier::Gb16 => "16 GB",
        HardwareTier::Gb24Plus => "24 GB+",
    }
}

fn preset_map_for_tier(
    tier: HardwareTier,
) -> BTreeMap<String, serde_json::Map<String, serde_json::Value>> {
    let mut map = BTreeMap::new();
    for engine_id in [
        WATERMARK_PROPAINTERX_ENGINE_ID,
        UPSCALE_FLASHVSR_PLUS_ENGINE_ID,
        WATERMARK_LAMA_ENGINE_ID,
        WATERMARK_DIFFUERASER_ENGINE_ID,
        MOSAIC_KUKKIRI_KIYO_V4_ENGINE_ID,
        MOSAIC_KUKKIRI_LTX_ENGINE_ID,
        UPSCALE_TSPAN_ENGINE_ID,
        UPSCALE_SEEDVR2_3B_ENGINE_ID,
        UPSCALE_SEEDVR2_7B_ENGINE_ID,
    ] {
        map.insert(engine_id.to_owned(), recommended_params(engine_id, tier));
    }
    map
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

#[derive(Clone)]
struct ActiveJob {
    summary: JobSummary,
    cancel: Option<CancellationToken>,
    submit_order: u64,
}

#[derive(Debug, Serialize)]
pub struct SystemResourcesResponse {
    pub detected: bool,
    pub tier: HardwareTier,
    pub total_vram_mb: u64,
    pub available_vram_mb: u64,
    pub total_ram_gb: u64,
}

fn ram_bytes() -> Option<u64> {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetPhysicallyInstalledSystemMemory(total_kib: *mut u64) -> i32;
        }
        let mut kib = 0u64;
        // SAFETY: Windows writes one u64 to the caller-owned output buffer.
        if unsafe { GetPhysicallyInstalledSystemMemory(&mut kib) } == 0 {
            return None;
        }
        kib.checked_mul(1024)
    }
    #[cfg(target_os = "linux")]
    {
        fs::read_to_string("/proc/meminfo")
            .ok()?
            .lines()
            .find_map(|line| line.strip_prefix("MemTotal:"))?
            .split_whitespace()
            .next()?
            .parse::<u64>()
            .ok()?
            .checked_mul(1024)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        None
    }
}

fn default_power_grace_seconds() -> u64 {
    60
}

#[derive(Debug, Deserialize)]
pub struct SchedulePowerActionInput {
    pub action: PowerAction,
    #[serde(default = "default_power_grace_seconds")]
    pub grace_seconds: u64,
    #[serde(default = "default_true")]
    pub only_if_all_succeeded: bool,
    #[serde(default)]
    pub tracked_job_ids: Vec<String>,
}
#[derive(Debug, Serialize)]
pub struct PowerActionStatusResponse {
    pub scheduled: bool,
    pub action: PowerAction,
    pub status: String,
}
#[derive(Debug, Clone, Serialize)]
pub struct PowerCountdownEvent {
    pub action: PowerAction,
    pub remaining_seconds: u64,
    pub status: String,
    pub message: Option<String>,
}

struct ProtectedWork(Arc<AtomicU64>);

impl Drop for ProtectedWork {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Release);
    }
}

fn queue_blocks_power(jobs: &[JobSummary], ids: &[String], require_success: bool) -> bool {
    jobs.iter()
        .any(|j| matches!(j.state.as_str(), "running" | "queued"))
        || (require_success && ids.is_empty())
        || ids.iter().any(|id| {
            !jobs
                .iter()
                .any(|j| j.id == *id && (!require_success || j.state == "completed"))
        })
}

enum PowerState {
    Idle,
    Countdown(CancellationToken),
    Executing,
}

pub struct AppRuntime {
    data_dir: PathBuf,
    engines_dir: PathBuf,
    catalog: EngineCatalog,
    installer: Arc<EngineInstaller>,
    sqlite: Arc<SqliteStore>,
    secrets: Arc<dyn SecretStore>,
    scheduler: Scheduler,
    gpu_monitor: Arc<dyn GpuMonitor>,
    media_tools: MediaTools,
    jobs: Arc<Mutex<HashMap<String, ActiveJob>>>,
    profile_lock: Mutex<()>,
    used_approvals: Mutex<HashSet<Uuid>>,
    protected_work: Arc<AtomicU64>,
    power: Mutex<PowerState>,
    next_job_order: AtomicU64,
    engine_command_overrides: HashMap<String, EngineCommand>,
}

impl AppRuntime {
    pub fn initialize_default() -> Result<Self, String> {
        let data_dir = resolve_data_dir();
        let engines_dir = resolve_engines_dir();
        let uv_provider: Arc<dyn UvProvider> =
            Arc::new(GithubUvProvider::new().map_err(|error| error.to_string())?);
        #[cfg(any(windows, target_os = "linux"))]
        let secrets: Arc<dyn SecretStore> = Arc::new(hinomo_runtime::keyring::OsSecretStore);
        #[cfg(not(any(windows, target_os = "linux")))]
        let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecretStore::default());
        let transport: Arc<dyn TranslationTransport> = Arc::new(
            OpenAiTransport::new(secrets.clone(), Duration::from_secs(60))
                .map_err(|error| error.to_string())?,
        );
        Self::new_with_services(
            data_dir,
            engines_dir,
            Arc::new(NvidiaSmi::default()),
            uv_provider,
            MediaTools::default(),
            None,
            secrets,
            transport,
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
        Self::new_with_services(
            data_dir,
            engines_dir,
            gpu_monitor,
            uv_provider,
            media_tools,
            engine_command_override,
            Arc::new(MemorySecretStore::default()),
            Arc::new(DisabledTranslationTransport),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new_with_services(
        data_dir: PathBuf,
        engines_dir: PathBuf,
        gpu_monitor: Arc<dyn GpuMonitor>,
        uv_provider: Arc<dyn UvProvider>,
        media_tools: MediaTools,
        engine_command_override: Option<EngineCommand>,
        secrets: Arc<dyn SecretStore>,
        translation_transport: Arc<dyn TranslationTransport>,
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
        let supervisor = Supervisor::new(gpu_monitor.clone(), SupervisorConfig::default());
        let translation = TranslationService::new(translation_transport, Duration::from_secs(30));
        let scheduler = Scheduler::new(
            supervisor,
            translation,
            sqlite.clone(),
            &work_root,
            &private_root,
            Arc::new(NoCompletionHook),
        )
        .map_err(|error| error.to_string())?;

        let mut engine_command_overrides = HashMap::new();
        if let Some(command) = engine_command_override {
            engine_command_overrides.insert(WATERMARK_LAMA_ENGINE_ID.to_owned(), command);
        }

        Ok(Self {
            data_dir,
            engines_dir,
            catalog,
            installer,
            sqlite,
            secrets,
            scheduler,
            gpu_monitor,
            media_tools,
            jobs: Arc::new(Mutex::new(HashMap::new())),
            profile_lock: Mutex::new(()),
            used_approvals: Mutex::default(),
            protected_work: Arc::default(),
            power: Mutex::new(PowerState::Idle),
            next_job_order: AtomicU64::new(1),
            engine_command_overrides,
        })
    }

    pub fn with_engine_command_overrides(
        mut self,
        overrides: HashMap<String, EngineCommand>,
    ) -> Self {
        self.engine_command_overrides.extend(overrides);
        self
    }

    fn resolve_engine_command(&self, engine_id: &str) -> Result<EngineCommand, String> {
        if let Some(command) = self.engine_command_overrides.get(engine_id) {
            return Ok(command.clone());
        }
        self.installer
            .resolve_engine_command(engine_id)
            .map_err(|error| error.to_string())
    }

    fn resolve_lama_command(&self) -> Result<EngineCommand, String> {
        self.resolve_engine_command(WATERMARK_LAMA_ENGINE_ID)
    }

    pub async fn get_system_resources(&self) -> SystemResourcesResponse {
        let (gpu, ram) = tokio::join!(
            self.detect_hardware_tier(),
            tokio::task::spawn_blocking(ram_bytes)
        );
        SystemResourcesResponse {
            detected: gpu.detected,
            tier: gpu.tier,
            total_vram_mb: gpu.total_vram_mb,
            available_vram_mb: gpu.available_vram_mb,
            total_ram_gb: ram.ok().flatten().unwrap_or_default().div_ceil(1 << 30),
        }
    }

    fn lock_power(&self) -> Result<std::sync::MutexGuard<'_, PowerState>, String> {
        self.power
            .lock()
            .map_err(|_| "power state unavailable".to_string())
    }

    fn reserve_job_start(&self) -> Result<std::sync::MutexGuard<'_, PowerState>, String> {
        let guard = self.lock_power()?;
        match &*guard {
            PowerState::Executing => return Err("power action in progress".into()),
            PowerState::Countdown(token) => token.cancel(),
            PowerState::Idle => {}
        }
        Ok(guard)
    }

    pub fn cancel_power_action(&self) -> Result<bool, String> {
        if let PowerState::Countdown(token) = &*self.lock_power()? {
            if !token.is_cancelled() {
                token.cancel();
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn begin_protected_work(&self) -> Result<ProtectedWork, String> {
        let _guard = self.reserve_job_start()?;
        self.protected_work.fetch_add(1, Ordering::Release);
        Ok(ProtectedWork(self.protected_work.clone()))
    }

    fn power_blocked(&self, require_success: bool, ids: &[String]) -> Result<bool, String> {
        Ok(self.protected_work.load(Ordering::Acquire) != 0
            || queue_blocks_power(&self.list_jobs()?, ids, require_success))
    }

    pub fn schedule_power_action(
        self: &Arc<Self>,
        input: SchedulePowerActionInput,
        emit: impl Fn(PowerCountdownEvent) -> Result<(), String> + Send + Sync + 'static,
    ) -> Result<PowerActionStatusResponse, String> {
        self.schedule_with_executor(input, emit, Arc::new(OsPowerExecutor))
    }

    fn schedule_with_executor(
        self: &Arc<Self>,
        input: SchedulePowerActionInput,
        emit: impl Fn(PowerCountdownEvent) -> Result<(), String> + Send + Sync + 'static,
        executor: Arc<dyn PowerExecutor>,
    ) -> Result<PowerActionStatusResponse, String> {
        let SchedulePowerActionInput {
            action,
            grace_seconds,
            only_if_all_succeeded,
            tracked_job_ids,
        } = input;
        let mut guard = self.lock_power()?;
        if action == PowerAction::None
            || !matches!(*guard, PowerState::Idle)
            || self.power_blocked(only_if_all_succeeded, &tracked_job_ids)?
        {
            drop(guard);
            emit(PowerCountdownEvent {
                action,
                remaining_seconds: 0,
                status: "skipped".into(),
                message: None,
            })?;
            return Ok(PowerActionStatusResponse {
                scheduled: false,
                action,
                status: "skipped".into(),
            });
        }
        let token = CancellationToken::new();
        *guard = PowerState::Countdown(token.clone());
        drop(guard);
        let countdown = move |remaining_seconds| PowerCountdownEvent {
            action,
            remaining_seconds,
            status: "countdown".into(),
            message: None,
        };
        if let Err(error) = emit(countdown(grace_seconds)) {
            token.cancel();
            *self.lock_power()? = PowerState::Idle;
            return Err(error);
        }
        let runtime = self.clone();
        tokio::spawn(async move {
            let plan = PowerExecutionPlan {
                action,
                grace_seconds,
            };
            let mut blocked = None;
            let outcome = plan
                .run(executor.as_ref(), &token, |remaining_seconds| {
                    if remaining_seconds != grace_seconds {
                        if let Err(error) = emit(countdown(remaining_seconds)) {
                            blocked = Some(error);
                            token.cancel();
                            return;
                        }
                    }
                    if remaining_seconds == 0 {
                        let check = runtime.lock_power().and_then(|mut state| {
                            if token.is_cancelled() {
                                return Ok(());
                            }
                            if runtime.power_blocked(only_if_all_succeeded, &tracked_job_ids)? {
                                return Err("job state prevents power action".into());
                            }
                            *state = PowerState::Executing;
                            Ok(())
                        });
                        if let Err(reason) = check {
                            blocked = Some(reason);
                            token.cancel();
                        }
                    }
                })
                .await;
            let (status, message) = match outcome {
                Ok(PowerOutcome::Executed(_)) => ("executed", None),
                Ok(PowerOutcome::Cancelled) if blocked.is_none() => ("cancelled", None),
                Ok(_) => ("skipped", blocked),
                Err(e) => ("failed", Some(e.to_string())),
            };
            if let Ok(mut guard) = runtime.lock_power() {
                *guard = PowerState::Idle;
            }
            if emit(PowerCountdownEvent {
                action,
                remaining_seconds: 0,
                status: status.into(),
                message,
            })
            .is_err()
            {
                eprintln!("Failed to deliver terminal power event: {status}");
            }
        });
        Ok(PowerActionStatusResponse {
            scheduled: true,
            action,
            status: "countdown".into(),
        })
    }

    pub async fn detect_hardware_tier(&self) -> HardwareTierResponse {
        match runtime_detect_hardware_tier(self.gpu_monitor.as_ref()).await {
            Ok(detected) => HardwareTierResponse {
                detected: true,
                tier: detected.tier,
                tier_key: hardware_tier_key(detected.tier).to_owned(),
                tier_label: hardware_tier_label(detected.tier).to_owned(),
                total_vram_mb: detected.total_vram_mb,
                available_vram_mb: detected.available_vram_mb,
                recommended_params: preset_map_for_tier(detected.tier),
            },
            Err(_) => {
                let fallback = HardwareTier::Below8Gb;
                HardwareTierResponse {
                    detected: false,
                    tier: fallback,
                    tier_key: hardware_tier_key(fallback).to_owned(),
                    tier_label: hardware_tier_label(fallback).to_owned(),
                    total_vram_mb: 0,
                    available_vram_mb: 0,
                    recommended_params: preset_map_for_tier(fallback),
                }
            }
        }
    }

    pub async fn probe_media(&self, path: PathBuf) -> Result<ProbeMediaResponse, String> {
        let work = self.begin_protected_work()?;
        let tools = self.media_tools.clone();
        tokio::task::spawn_blocking(move || {
            let _work = work;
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
        let work = self.begin_protected_work()?;
        let tools = self.media_tools.clone();
        tokio::task::spawn_blocking(move || {
            let _work = work;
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
            let weights = hinomo_runtime::installer::engine_weights_status(
                &self.data_dir,
                &self.engines_dir,
                &entry.id,
            );
            items.push(EngineCatalogItem {
                weights_ready: weights.weights_ready,
                weights_bytes: weights.weights_bytes,
                weights_path: weights
                    .weights_path
                    .map(|p| p.to_string_lossy().into_owned()),
                weights_note: weights.weights_note,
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
        let _work = self.begin_protected_work()?;
        self.installer
            .install(&engine_id, accepted_license, &mut on_progress)
            .await
            .map_err(|error| error.to_string())
    }

    pub fn uninstall_engine(&self, engine_id: &str) -> Result<(), String> {
        let _work = self.begin_protected_work()?;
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
        let _work = self.begin_protected_work()?;
        self.installer
            .register_byob_path(engine_id, sdk_path, accepted_license)
            .map_err(|error| error.to_string())
    }

    pub fn list_translation_profiles(&self) -> Result<Vec<TranslationProfileView>, String> {
        let profiles = self
            .sqlite
            .list_translation_profiles()
            .map_err(|error| error.to_string())?;
        let mut views = Vec::with_capacity(profiles.len());
        for profile in profiles {
            let has_credential = match profile.credential_id.as_deref() {
                Some(cid) => self.secrets.get(cid).ok().flatten().is_some(),
                None => false,
            };
            views.push(TranslationProfileView {
                id: profile.id,
                name: profile.name,
                base_url: profile.base_url,
                model: profile.model,
                is_local: profile.is_local,
                has_credential,
            });
        }
        Ok(views)
    }

    pub fn save_translation_profile(
        &self,
        input: SaveTranslationProfileInput,
    ) -> Result<TranslationProfileView, String> {
        let id = input
            .id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("profile-{}", Uuid::new_v4()));
        let name = input.name.trim().to_owned();
        let base_url = input.base_url.trim().to_owned();
        let model = input.model.trim().to_owned();
        if name.is_empty() || base_url.is_empty() || model.is_empty() {
            return Err("Profile name, base URL, and model are required".to_owned());
        }

        // Validate endpoint security and honest local/remote flag before touching SecretStore.
        let validated =
            TranslationEndpoint::new(&base_url, &model, None).map_err(|error| error.to_string())?;
        let actual_is_local = validated.location() == TranslationLocation::Local;
        if input.is_local != actual_is_local {
            return Err(
                "Profile location mismatch: local must use a loopback URL and remote must use HTTPS"
                    .to_owned(),
            );
        }

        let _profile_guard = self
            .profile_lock
            .lock()
            .map_err(|_| "translation profile lock poisoned".to_owned())?;
        let existing = self
            .sqlite
            .load_translation_profile(&id)
            .map_err(|error| error.to_string())?;
        let existing_credential_id = existing
            .as_ref()
            .and_then(|profile| profile.credential_id.clone());

        let new_api_key = input
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        // MINOR-1: Block silently carrying an existing API key over to a different origin or local/remote mode.
        if let (Some(prev), Some(_)) = (existing.as_ref(), existing_credential_id.as_ref()) {
            let prev_origin = TranslationEndpoint::new(&prev.base_url, &prev.model, None)
                .map(|ep| ep.url().origin().ascii_serialization())
                .ok();
            let new_origin = validated.url().origin().ascii_serialization();
            let origin_changed = prev_origin.as_deref() != Some(new_origin.as_str());
            let location_changed = prev.is_local != input.is_local;
            if (origin_changed || location_changed) && new_api_key.is_none() && !input.clear_api_key
            {
                return Err(
                    "Changing endpoint origin or local/remote mode requires entering a new API key or explicitly clearing the stored key"
                        .to_owned(),
                );
            }
        }

        // MAJOR-2: Copy-on-Write UUID swap so SQLite failures never corrupt or lose an existing Keyring key.
        let (credential_id, created_credential_id, old_credential_to_delete) =
            if input.clear_api_key {
                (None, None, existing_credential_id)
            } else if let Some(api_key) = new_api_key {
                let fresh = format!("hinomo-translation-{}", Uuid::new_v4());
                self.secrets
                    .set(&fresh, api_key)
                    .map_err(|_| "failed to save API key to OS keyring".to_string())?;
                (Some(fresh.clone()), Some(fresh), existing_credential_id)
            } else {
                (existing_credential_id, None, None)
            };

        let stored = StoredTranslationProfile {
            id: id.clone(),
            name: name.clone(),
            base_url: base_url.clone(),
            model: model.clone(),
            is_local: input.is_local,
            credential_id: credential_id.clone(),
        };
        if let Err(error) = self.sqlite.save_translation_profile(&stored) {
            if let Some(fresh_cid) = created_credential_id.as_deref() {
                let _ = self.secrets.delete(fresh_cid);
            }
            return Err(error.to_string());
        }

        // Delete superseded/cleared credential only after SQLite commit succeeds.
        if let Some(old_cid) = old_credential_to_delete.as_deref() {
            if Some(old_cid) != credential_id.as_deref() {
                let _ = self.secrets.delete(old_cid);
            }
        }

        let has_credential = match credential_id.as_deref() {
            Some(cid) => self.secrets.get(cid).ok().flatten().is_some(),
            None => false,
        };
        Ok(TranslationProfileView {
            id,
            name,
            base_url,
            model,
            is_local: input.is_local,
            has_credential,
        })
    }

    pub fn delete_translation_profile(&self, id: &str) -> Result<bool, String> {
        let _profile_guard = self
            .profile_lock
            .lock()
            .map_err(|_| "translation profile lock poisoned".to_owned())?;
        let Some(existing) = self
            .sqlite
            .load_translation_profile(id)
            .map_err(|error| error.to_string())?
        else {
            return Ok(false);
        };
        // Delete Keyring secret first so failures keep the SQLite reference intact for retry.
        if let Some(cid) = existing.credential_id.as_deref() {
            self.secrets
                .delete(cid)
                .map_err(|_| "failed to delete API key from OS keyring".to_string())?;
        }
        self.sqlite
            .delete_translation_profile(id)
            .map_err(|error| error.to_string())
    }

    pub fn list_term_dictionaries(&self) -> Result<Vec<TermDictionaryView>, String> {
        let items = self
            .sqlite
            .list_term_dictionaries()
            .map_err(|error| error.to_string())?;
        Ok(items
            .into_iter()
            .map(|(name, dict)| TermDictionaryView {
                name,
                entries: dict.entries,
            })
            .collect())
    }

    pub fn save_term_dictionary(
        &self,
        input: SaveTermDictionaryInput,
    ) -> Result<TermDictionaryView, String> {
        let name = input.name.trim().to_owned();
        if name.is_empty() {
            return Err("Term Dictionary name is required".to_owned());
        }
        let mut entries = Vec::with_capacity(input.entries.len());
        for entry in input.entries {
            let source = entry.source.trim().to_owned();
            let target = entry.target.trim().to_owned();
            if source.is_empty() || target.is_empty() {
                return Err(
                    "Every Term Dictionary entry requires source and target text".to_owned(),
                );
            }
            entries.push(TermEntry { source, target });
        }
        let dict = TermDictionary {
            entries: entries.clone(),
        };
        self.sqlite
            .save_term_dictionary(&name, &dict)
            .map_err(|error| error.to_string())?;
        Ok(TermDictionaryView { name, entries })
    }

    pub fn delete_term_dictionary(&self, name: &str) -> Result<bool, String> {
        self.sqlite
            .delete_term_dictionary(name)
            .map_err(|error| error.to_string())
    }

    fn build_subtitle_job_spec(
        &self,
        job_id: &str,
        private_mode: bool,
        input: &SubtitleJobInput,
    ) -> Result<SubtitleJobSpec, String> {
        let mut stt_params = match input.stt_engine_id.as_str() {
            STT_KOTOBA_WHISPER_ENGINE_ID => SttEngineParams::kotoba_whisper(),
            STT_WHISPERX_ENGINE_ID => SttEngineParams::whisperx(),
            other => return Err(format!("unsupported STT Engine: {other}")),
        };
        stt_params.language = input.source_language.trim().to_owned();
        stt_params.dry_run_stt = input.dry_run_stt;
        stt_params.validate().map_err(|error| error.to_string())?;
        let stt_command = self.resolve_engine_command(&stt_params.engine_id)?;

        let remote_id = input
            .remote_profile_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let local_id = input
            .local_profile_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        let remote = match remote_id {
            Some(id) => {
                let profile = self
                    .sqlite
                    .load_translation_profile(id)
                    .map_err(|error| error.to_string())?
                    .ok_or_else(|| format!("remote Translation Profile not found: {id}"))?;
                let endpoint = TranslationEndpoint::new(
                    &profile.base_url,
                    &profile.model,
                    profile.credential_id,
                )
                .map_err(|error| error.to_string())?;
                if endpoint.location() != TranslationLocation::Remote {
                    return Err("selected remote profile is not a remote HTTPS endpoint".to_owned());
                }
                Some(endpoint)
            }
            None => None,
        };

        let local = match local_id {
            Some(id) => {
                let profile = self
                    .sqlite
                    .load_translation_profile(id)
                    .map_err(|error| error.to_string())?
                    .ok_or_else(|| format!("local Translation Profile not found: {id}"))?;
                let endpoint = TranslationEndpoint::new(
                    &profile.base_url,
                    &profile.model,
                    profile.credential_id,
                )
                .map_err(|error| error.to_string())?;
                if endpoint.location() != TranslationLocation::Local {
                    return Err("selected local profile is not a loopback endpoint".to_owned());
                }
                Some(endpoint)
            }
            None => None,
        };

        let approval = if private_mode && input.approve_private_remote {
            let endpoint = remote
                .as_ref()
                .filter(|_| !input.local_only)
                .ok_or("private approval requires a remote profile")?;
            let origin = endpoint.url().origin().ascii_serialization();
            if input.approved_private_remote_origin.as_deref() != Some(origin.as_str()) {
                return Err("private approval origin missing or changed".into());
            }
            let id = input
                .private_remote_approval_id
                .as_deref()
                .and_then(|s| Uuid::parse_str(s).ok())
                .ok_or("missing private approval ID")?;
            if !self
                .used_approvals
                .lock()
                .map_err(|_| "approval registry unavailable")?
                .insert(id)
            {
                return Err("private approval already consumed".into());
            }
            Some(SessionApproval::explicitly_approve(job_id, endpoint))
        } else {
            None
        };
        let translation = if remote.is_some() || local.is_some() {
            let dictionary = match input
                .dictionary_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(name) => self
                    .sqlite
                    .load_term_dictionary(name)
                    .map_err(|error| error.to_string())?
                    .ok_or_else(|| format!("Term Dictionary not found: {name}"))?,
                None => TermDictionary::default(),
            };
            let local_required_vram_mb = if local.is_some() {
                input.local_required_vram_mb.max(1)
            } else {
                0
            };
            let chunk_lines = NonZeroUsize::new(input.chunk_lines.unwrap_or(4))
                .ok_or_else(|| "chunk_lines must be at least 1".to_owned())?;
            Some(SubtitleTranslationConfig {
                target_language: input.target_language.trim().to_owned(),
                dictionary,
                chunk_lines,
                overlap: 1,
                remote,
                local,
                local_required_vram_mb,
                approval,
                local_only: input.local_only,
            })
        } else {
            None
        };

        Ok(SubtitleJobSpec {
            stt_command,
            stt_params,
            translation,
            output_options: SubtitleOutputOptions {
                write_srt: input.write_srt,
                dual_subtitles: input.dual_subtitles,
                soft_mux: input.soft_mux,
                target_language: input.target_language.trim().to_owned(),
            },
            required_vram_mb: 0,
        })
    }

    pub async fn run_preview_sample(
        &self,
        input: PreviewSampleInput,
    ) -> Result<PreviewSampleResponse, String> {
        let _work = self.begin_protected_work()?;
        let source_media =
            SourceMedia::new(input.source_path).map_err(|error| error.to_string())?;
        let range =
            ClipRange::new(input.start_ms, input.end_ms).map_err(|error| error.to_string())?;
        let sample = PreviewSample::new(range).map_err(|error| error.to_string())?;
        let result = if input.stages.is_empty() {
            let command = self.resolve_lama_command()?;
            self.scheduler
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
        } else {
            let (_, stages) = self.video_specs(input.stages, input.hardware_tier)?;
            self.scheduler
                .run_preview_stages(
                    &self.media_tools,
                    PreviewStagesRequest {
                        hardware_tier: input.hardware_tier,
                        source_media,
                        sample,
                        stages,
                        private_mode: PrivateMode(input.private_mode),
                        frame_samples: input.frame_samples,
                    },
                    CancellationToken::new(),
                )
                .await
        }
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

    fn build_stage_specs(
        &self,
        input: &SubmitJobInput,
    ) -> Result<(StageOrder, Vec<VideoStageSpec>), String> {
        let stage_inputs = if input.stages.is_empty() {
            vec![VideoStageInput::WatermarkRemoval {
                keep_zones: Default::default(),
                auto_detect: Default::default(),
                neighbor_length: Default::default(),
                ref_stride: Default::default(),
                subvideo_length: Default::default(),
                raft_iter: Default::default(),
                mask_dilation: Default::default(),
                fp16: Default::default(),
                engine_id: WATERMARK_LAMA_ENGINE_ID.to_owned(),
                mask_regions: input.mask_regions.clone(),
                crop_padding: Some(input.crop_padding),
                chunk_frames: None,
                max_img_size: None,
                num_inference_steps: None,
                model_path: None,
                dry_run_inpaint: input.dry_run_inpaint,
            }]
        } else {
            input.stages.clone()
        };

        self.video_specs(stage_inputs, input.hardware_tier)
    }
    fn video_specs(
        &self,
        stage_inputs: Vec<VideoStageInput>,
        hardware_tier: Option<HardwareTier>,
    ) -> Result<(StageOrder, Vec<VideoStageSpec>), String> {
        let mut order = Vec::with_capacity(stage_inputs.len());
        let mut specs = Vec::with_capacity(stage_inputs.len());
        for stage_input in stage_inputs {
            match stage_input {
                VideoStageInput::WatermarkRemoval {
                    keep_zones,
                    auto_detect,
                    neighbor_length,
                    ref_stride,
                    subvideo_length,
                    raft_iter,
                    mask_dilation,
                    fp16,
                    engine_id,
                    mask_regions,
                    crop_padding,
                    chunk_frames,
                    max_img_size,
                    num_inference_steps,
                    model_path,
                    dry_run_inpaint,
                } => {
                    if !keep_zones.is_empty() {
                        validate_mask_regions(&keep_zones).map_err(|e| e.to_string())?;
                    }
                    let auto_enabled = match &auto_detect {
                        None => false,
                        Some(cfg) => cfg
                            .get("enabled")
                            .and_then(|v| v.as_bool())
                            .ok_or("auto_detect.enabled must be a boolean")?,
                    };
                    if let Some(cfg) = &auto_detect {
                        let valid = |key: &str| {
                            cfg[key].as_array().is_some_and(|values| {
                                !values.is_empty()
                                    && values.iter().all(|v| {
                                        v.as_str().is_some_and(|s| {
                                            !s.trim().is_empty() && s.trim() != "re:"
                                        })
                                    })
                            })
                        };
                        match cfg["backend"].as_str().unwrap_or("auto") {
                            "ocr" if !valid("target_texts") => {
                                return Err("INVALID_INPUT: OCR requires explicit target_texts; visual prompts are unsupported".into());
                            }
                            "auto" | "florence2"
                                if auto_enabled
                                    && mask_regions.is_empty()
                                    && !valid("target_texts")
                                    && !valid("prompts") =>
                            {
                                return Err("INVALID_INPUT: auto_detect requires target_texts or prompts without a manual mask".into());
                            }
                            _ => {}
                        }
                    }
                    if engine_id != WATERMARK_PROPAINTERX_ENGINE_ID
                        && (auto_enabled || !keep_zones.is_empty())
                    {
                        return Err("auto_detect and keep_zones require ProPainterX".into());
                    }
                    if !mask_regions.is_empty() || !auto_enabled {
                        validate_mask_regions(&mask_regions).map_err(|e| e.to_string())?;
                    }
                    let mut mask_params = non_null_params(
                        serde_json::json!({"mask_regions":mask_regions,"auto_detect":auto_detect}),
                    );
                    if !keep_zones.is_empty() {
                        mask_params.insert("keep_zones".into(), serde_json::json!(keep_zones));
                    }
                    match engine_id.as_str() {
                        WATERMARK_PROPAINTERX_ENGINE_ID => {
                            if [
                                (neighbor_length, 2),
                                (ref_stride, 1),
                                (subvideo_length, 2),
                                (raft_iter, 1),
                                (mask_dilation, 0),
                                (crop_padding, 0),
                            ]
                            .into_iter()
                            .any(|(value, min)| value.is_some_and(|n| !(min..=4096).contains(&n)))
                                || model_path
                                    .as_ref()
                                    .is_some_and(|p| p.to_string_lossy().trim().is_empty())
                            {
                                return Err("invalid ProPainterX frame parameters".into());
                            }
                            let command = self.resolve_engine_command(&engine_id)?;
                            let mut params = mask_params;
                            let options = serde_json::json!({
                                "neighbor_length": neighbor_length,
                                "ref_stride": ref_stride,
                                "subvideo_length": subvideo_length,
                                "raft_iter": raft_iter,
                                "mask_dilation": mask_dilation,
                                "fp16": fp16,
                                "crop_padding": crop_padding,
                                "dry_run_inpaint": dry_run_inpaint,
                                "model_path": model_path,
                            });
                            params.extend(non_null_params(options));
                            order.push(Stage::WatermarkRemoval);
                            specs.push(VideoStageSpec::custom(
                                Stage::WatermarkRemoval,
                                engine_id,
                                command,
                                params,
                            ));
                        }
                        WATERMARK_LAMA_ENGINE_ID => {
                            let command = self.resolve_engine_command(&engine_id)?;
                            let mut params = mask_params;
                            if let Some(padding) = crop_padding {
                                params.insert("crop_padding".into(), serde_json::json!(padding));
                            }
                            params.insert(
                                "dry_run_inpaint".into(),
                                serde_json::json!(dry_run_inpaint),
                            );
                            let mut spec = VideoStageSpec::custom(
                                Stage::WatermarkRemoval,
                                engine_id,
                                command,
                                params,
                            );
                            spec.artifact_name = Some(PathBuf::from("watermark-lama.mkv"));
                            order.push(Stage::WatermarkRemoval);
                            specs.push(spec);
                        }
                        WATERMARK_DIFFUERASER_ENGINE_ID => {
                            let command = self.resolve_engine_command(&engine_id)?;
                            let defaults = hardware_tier
                                .map(|tier| {
                                    recommended_params(WATERMARK_DIFFUERASER_ENGINE_ID, tier)
                                })
                                .unwrap_or_default();
                            let effective_padding = crop_padding.unwrap_or_else(|| {
                                defaults
                                    .get("crop_padding")
                                    .and_then(serde_json::Value::as_u64)
                                    .unwrap_or(64) as u32
                            });
                            let effective_chunk = chunk_frames.unwrap_or_else(|| {
                                defaults
                                    .get("chunk_frames")
                                    .and_then(serde_json::Value::as_u64)
                                    .unwrap_or(16) as u32
                            });
                            let effective_max_img = max_img_size.unwrap_or_else(|| {
                                defaults
                                    .get("max_img_size")
                                    .and_then(serde_json::Value::as_u64)
                                    .unwrap_or(960) as u32
                            });
                            let effective_steps = num_inference_steps.unwrap_or_else(|| {
                                defaults
                                    .get("num_inference_steps")
                                    .and_then(serde_json::Value::as_u64)
                                    .unwrap_or(2) as u32
                            });
                            if let Some(path) = &model_path {
                                if path.as_os_str().is_empty() {
                                    return Err("DiffuEraser model_path cannot be empty".to_owned());
                                }
                            }
                            WatermarkDiffuEraserParams {
                                mask_regions,
                                crop_padding: effective_padding,
                                chunk_frames: effective_chunk,
                                max_img_size: effective_max_img,
                                num_inference_steps: effective_steps,
                                dry_run_inpaint,
                            }
                            .validate_settings()
                            .map_err(|error| error.to_string())?;
                            let mut params = mask_params;
                            if let Some(padding) = crop_padding {
                                params.insert("crop_padding".into(), serde_json::json!(padding));
                            }
                            if let Some(frames) = chunk_frames {
                                params.insert("chunk_frames".into(), serde_json::json!(frames));
                            }
                            if let Some(size) = max_img_size {
                                params.insert("max_img_size".into(), serde_json::json!(size));
                            }
                            if let Some(steps) = num_inference_steps {
                                params
                                    .insert("num_inference_steps".into(), serde_json::json!(steps));
                            }
                            if let Some(path) = model_path {
                                params.insert(
                                    "model_path".into(),
                                    serde_json::json!(path.to_string_lossy()),
                                );
                            }
                            params.insert(
                                "dry_run_inpaint".into(),
                                serde_json::json!(dry_run_inpaint),
                            );
                            let mut spec = VideoStageSpec::custom(
                                Stage::WatermarkRemoval,
                                engine_id,
                                command,
                                params,
                            );
                            spec.artifact_name = Some(PathBuf::from("watermark-diffueraser.mkv"));
                            order.push(Stage::WatermarkRemoval);
                            specs.push(spec);
                        }
                        other => return Err(format!("unsupported watermark Engine: {other}")),
                    }
                }
                VideoStageInput::MosaicRestoration {
                    engine_id,
                    model,
                    sensitivity,
                    staged_mode,
                    staged_passes,
                    min_free_vram_mb,
                    skip_check,
                    dry_run_restore,
                } => match engine_id.as_str() {
                    MOSAIC_KUKKIRI_KIYO_V4_ENGINE_ID => {
                        let command = self.resolve_engine_command(&engine_id)?;
                        let defaults = hardware_tier
                            .map(|tier| recommended_params(MOSAIC_KUKKIRI_KIYO_V4_ENGINE_ID, tier))
                            .unwrap_or_default();
                        let effective_model = model.clone().unwrap_or_else(|| {
                            defaults
                                .get("model")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or("kiyo-v4")
                                .to_owned()
                        });
                        let effective_sensitivity = sensitivity.clone().unwrap_or_else(|| {
                            defaults
                                .get("sensitivity")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or("high")
                                .to_owned()
                        });
                        MosaicKukkiriParams {
                            model: effective_model,
                            sensitivity: effective_sensitivity,
                            skip_check,
                            dry_run_restore,
                        }
                        .validate()
                        .map_err(|error| error.to_string())?;
                        let mut params = serde_json::Map::new();
                        if let Some(model) = model {
                            params.insert("model".into(), serde_json::json!(model));
                        }
                        if let Some(sensitivity) = sensitivity {
                            params.insert("sensitivity".into(), serde_json::json!(sensitivity));
                        }
                        params.insert("skip_check".into(), serde_json::json!(skip_check));
                        params.insert("dry_run_restore".into(), serde_json::json!(dry_run_restore));
                        let mut spec = VideoStageSpec::custom(
                            Stage::MosaicRestoration,
                            engine_id,
                            command,
                            params,
                        );
                        spec.artifact_name = Some(PathBuf::from("mosaic-kukkiri-kiyo-v4.mkv"));
                        order.push(Stage::MosaicRestoration);
                        specs.push(spec);
                    }
                    MOSAIC_KUKKIRI_LTX_ENGINE_ID => {
                        let command = self.resolve_engine_command(&engine_id)?;
                        let defaults = hardware_tier
                            .map(|tier| recommended_params(MOSAIC_KUKKIRI_LTX_ENGINE_ID, tier))
                            .unwrap_or_default();
                        let effective_model = model.clone().unwrap_or_else(|| {
                            defaults
                                .get("model")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or("kiyo-ltx-v1.2")
                                .to_owned()
                        });
                        let effective_sensitivity = sensitivity.clone().unwrap_or_else(|| {
                            defaults
                                .get("sensitivity")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or("high")
                                .to_owned()
                        });
                        let effective_staged_mode = staged_mode.clone().unwrap_or_else(|| {
                            defaults
                                .get("staged_mode")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or("auto")
                                .to_owned()
                        });
                        let effective_staged_passes = staged_passes.unwrap_or_else(|| {
                            defaults
                                .get("staged_passes")
                                .and_then(serde_json::Value::as_u64)
                                .unwrap_or(3) as u32
                        });
                        let effective_min_free_vram_mb = min_free_vram_mb.unwrap_or(7680);
                        MosaicKukkiriLtxParams {
                            model: effective_model,
                            sensitivity: effective_sensitivity,
                            staged_mode: effective_staged_mode,
                            staged_passes: effective_staged_passes,
                            min_free_vram_mb: effective_min_free_vram_mb,
                            skip_check,
                            dry_run_restore,
                        }
                        .validate()
                        .map_err(|error| error.to_string())?;
                        let mut params = serde_json::Map::new();
                        params.insert(
                            "model".into(),
                            serde_json::json!(model.unwrap_or_else(|| "kiyo-ltx-v1.2".to_owned())),
                        );
                        if let Some(sensitivity) = sensitivity {
                            params.insert("sensitivity".into(), serde_json::json!(sensitivity));
                        }
                        if let Some(mode) = staged_mode {
                            params.insert("staged_mode".into(), serde_json::json!(mode));
                        }
                        if let Some(passes) = staged_passes {
                            params.insert("staged_passes".into(), serde_json::json!(passes));
                        }
                        if let Some(min_vram) = min_free_vram_mb {
                            params.insert("min_free_vram_mb".into(), serde_json::json!(min_vram));
                        }
                        params.insert("skip_check".into(), serde_json::json!(skip_check));
                        params.insert("dry_run_restore".into(), serde_json::json!(dry_run_restore));
                        let mut spec = VideoStageSpec::custom(
                            Stage::MosaicRestoration,
                            engine_id,
                            command,
                            params,
                        );
                        spec.artifact_name = Some(PathBuf::from("mosaic-kukkiri-kiyo-ltx-v12.mkv"));
                        order.push(Stage::MosaicRestoration);
                        specs.push(spec);
                    }
                    other => return Err(format!("unsupported mosaic Engine: {other}")),
                },
                VideoStageInput::Upscaling {
                    mode,
                    sparse_ratio,
                    local_range,
                    color_fix,
                    engine_id,
                    scale,
                    tile_size,
                    tile_overlap,
                    precision,
                    attention,
                    color_correction,
                    vae_encode_tile_size,
                    vae_decode_tile_size,
                    vae_overlap,
                    batch_size,
                    blocks_to_swap,
                    model_path,
                    dry_run_upscale,
                } => match engine_id.as_str() {
                    UPSCALE_FLASHVSR_PLUS_ENGINE_ID => {
                        let command = self.resolve_engine_command(&engine_id)?;
                        let params = non_null_params(serde_json::json!({
                            "scale": scale,
                            "tile_size": tile_size,
                            "tile_overlap": tile_overlap,
                            "attention": attention,
                            "mode": mode,
                            "sparse_ratio": sparse_ratio,
                            "local_range": local_range,
                            "color_fix": color_fix,
                            "model_path": model_path,
                            "dry_run_upscale": dry_run_upscale,
                        }));
                        order.push(Stage::Upscaling);
                        specs.push(VideoStageSpec::custom(
                            Stage::Upscaling,
                            engine_id,
                            command,
                            params,
                        ));
                    }
                    UPSCALE_TSPAN_ENGINE_ID => {
                        let command = self.resolve_engine_command(&engine_id)?;
                        let defaults = hardware_tier
                            .map(|tier| recommended_params(UPSCALE_TSPAN_ENGINE_ID, tier))
                            .unwrap_or_default();
                        let effective_scale = scale.unwrap_or_else(|| {
                            defaults
                                .get("scale")
                                .and_then(serde_json::Value::as_u64)
                                .unwrap_or(2) as u32
                        });
                        let effective_tile_size = tile_size.unwrap_or_else(|| {
                            defaults
                                .get("tile_size")
                                .and_then(serde_json::Value::as_u64)
                                .unwrap_or(512) as u32
                        });
                        let effective_tile_overlap = tile_overlap.unwrap_or_else(|| {
                            defaults
                                .get("tile_overlap")
                                .and_then(serde_json::Value::as_u64)
                                .unwrap_or(32) as u32
                        });
                        UpscaleTspanParams {
                            scale: effective_scale,
                            tile_size: effective_tile_size,
                            tile_overlap: effective_tile_overlap,
                            model_path: model_path.clone(),
                            dry_run_upscale,
                        }
                        .validate()
                        .map_err(|error| error.to_string())?;
                        let mut params = serde_json::Map::new();
                        if let Some(scale) = scale {
                            params.insert("scale".into(), serde_json::json!(scale));
                        }
                        if let Some(tile_size) = tile_size {
                            params.insert("tile_size".into(), serde_json::json!(tile_size));
                        }
                        if let Some(tile_overlap) = tile_overlap {
                            params.insert("tile_overlap".into(), serde_json::json!(tile_overlap));
                        }
                        if let Some(path) = model_path {
                            params.insert(
                                "model_path".into(),
                                serde_json::json!(path.to_string_lossy()),
                            );
                        }
                        params.insert("dry_run_upscale".into(), serde_json::json!(dry_run_upscale));
                        let mut spec =
                            VideoStageSpec::custom(Stage::Upscaling, engine_id, command, params);
                        spec.artifact_name = Some(PathBuf::from("upscale-tspan.mkv"));
                        order.push(Stage::Upscaling);
                        specs.push(spec);
                    }
                    UPSCALE_SEEDVR2_3B_ENGINE_ID | UPSCALE_SEEDVR2_7B_ENGINE_ID => {
                        let command = self.resolve_engine_command(&engine_id)?;
                        let is_7b = engine_id == UPSCALE_SEEDVR2_7B_ENGINE_ID;
                        let defaults = hardware_tier
                            .map(|tier| recommended_params(&engine_id, tier))
                            .unwrap_or_default();
                        let effective = UpscaleSeedVr2Params {
                            scale: scale.unwrap_or_else(|| {
                                defaults
                                    .get("scale")
                                    .and_then(serde_json::Value::as_u64)
                                    .unwrap_or(2) as u32
                            }),
                            precision: precision.clone().unwrap_or_else(|| {
                                defaults
                                    .get("precision")
                                    .and_then(serde_json::Value::as_str)
                                    .unwrap_or("fp8")
                                    .to_owned()
                            }),
                            attention: attention.clone().unwrap_or_else(|| {
                                defaults
                                    .get("attention")
                                    .and_then(serde_json::Value::as_str)
                                    .unwrap_or("sdpa")
                                    .to_owned()
                            }),
                            color_correction: color_correction.clone().unwrap_or_else(|| {
                                defaults
                                    .get("color_correction")
                                    .and_then(serde_json::Value::as_str)
                                    .unwrap_or("lab")
                                    .to_owned()
                            }),
                            vae_encode_tile_size: vae_encode_tile_size.unwrap_or_else(|| {
                                defaults
                                    .get("vae_encode_tile_size")
                                    .and_then(serde_json::Value::as_u64)
                                    .unwrap_or(512) as u32
                            }),
                            vae_decode_tile_size: vae_decode_tile_size.unwrap_or_else(|| {
                                defaults
                                    .get("vae_decode_tile_size")
                                    .and_then(serde_json::Value::as_u64)
                                    .unwrap_or(512) as u32
                            }),
                            vae_overlap: vae_overlap.unwrap_or_else(|| {
                                defaults
                                    .get("vae_overlap")
                                    .and_then(serde_json::Value::as_u64)
                                    .unwrap_or(64) as u32
                            }),
                            batch_size: batch_size.unwrap_or_else(|| {
                                defaults
                                    .get("batch_size")
                                    .and_then(serde_json::Value::as_u64)
                                    .unwrap_or(if is_7b { 1 } else { 5 })
                                    as u32
                            }),
                            blocks_to_swap: blocks_to_swap.unwrap_or_else(|| {
                                defaults
                                    .get("blocks_to_swap")
                                    .and_then(serde_json::Value::as_u64)
                                    .unwrap_or(if is_7b { 16 } else { 0 })
                                    as u32
                            }),
                            model_path: model_path.clone(),
                            dry_run_upscale,
                        };
                        effective.validate().map_err(|error| error.to_string())?;
                        let mut params = serde_json::Map::new();
                        params.insert("batch_constraint".into(), serde_json::json!("4n+1"));
                        if let Some(scale) = scale {
                            params.insert("scale".into(), serde_json::json!(scale));
                        }
                        if let Some(precision) = precision {
                            params.insert("precision".into(), serde_json::json!(precision));
                        }
                        if let Some(attention) = attention {
                            params.insert("attention".into(), serde_json::json!(attention));
                        }
                        if let Some(color_correction) = color_correction {
                            params.insert(
                                "color_correction".into(),
                                serde_json::json!(color_correction),
                            );
                        }
                        if let Some(tile) = vae_encode_tile_size {
                            params.insert("vae_encode_tile_size".into(), serde_json::json!(tile));
                        }
                        if let Some(tile) = vae_decode_tile_size {
                            params.insert("vae_decode_tile_size".into(), serde_json::json!(tile));
                        }
                        if let Some(overlap) = vae_overlap {
                            params.insert("vae_overlap".into(), serde_json::json!(overlap));
                        }
                        if let Some(batch) = batch_size {
                            params.insert("batch_size".into(), serde_json::json!(batch));
                        }
                        if let Some(swap) = blocks_to_swap {
                            params.insert("blocks_to_swap".into(), serde_json::json!(swap));
                        }
                        if let Some(path) = model_path {
                            params.insert(
                                "model_path".into(),
                                serde_json::json!(path.to_string_lossy()),
                            );
                        }
                        params.insert("dry_run_upscale".into(), serde_json::json!(dry_run_upscale));
                        let artifact_name = if is_7b {
                            "upscale-seedvr2-7b.mkv"
                        } else {
                            "upscale-seedvr2-3b.mkv"
                        };
                        let mut spec =
                            VideoStageSpec::custom(Stage::Upscaling, engine_id, command, params);
                        spec.artifact_name = Some(PathBuf::from(artifact_name));
                        order.push(Stage::Upscaling);
                        specs.push(spec);
                    }
                    other => return Err(format!("unsupported upscaling Engine: {other}")),
                },
            }
        }
        let stage_order = StageOrder::new(order).map_err(|error| error.to_string())?;
        for spec in &mut specs {
            spec.params = hinomo_runtime::pipeline::resolve_video_params(
                &self.catalog,
                &spec.engine_id,
                hardware_tier,
                &spec.params,
            )
            .map_err(|e| e.to_string())?;
        }
        Ok((stage_order, specs))
    }

    fn attach_job_runner<F>(
        &self,
        initial_summary: JobSummary,
        submit_order: u64,
        handle: JobHandle,
        mut progress_rx: mpsc::UnboundedReceiver<JobProgressUpdate>,
        on_event: F,
    ) -> Result<JobSummary, String>
    where
        F: Fn(JobProgressEvent) + Send + Sync + 'static,
    {
        let job_id = initial_summary.id.clone();
        let private_mode = initial_summary.private_mode;
        let stage_order = initial_summary.stage_order.clone();
        let run_generation = initial_summary.run_generation;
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
                    submit_order,
                },
            );
        }

        let jobs_ref = self.jobs.clone();
        let emitter = Arc::new(on_event);
        let emitter_progress = emitter.clone();
        let progress_job_id = job_id.clone();
        let progress_stage_order = stage_order.clone();
        let progress_handle = tokio::spawn(async move {
            while let Some(update) = progress_rx.recv().await {
                let completed_stages = if let Ok(mut guard) = jobs_ref.lock() {
                    if let Some(entry) = guard.get_mut(&progress_job_id) {
                        if entry.summary.run_generation == run_generation {
                            entry.summary.phase = update.phase.clone();
                            entry.summary.completed = update.completed;
                            entry.summary.total = update.total;
                            entry.summary.message = update.message.clone();
                        }
                        entry.summary.completed_stages.clone()
                    } else {
                        Vec::new()
                    }
                } else {
                    Vec::new()
                };
                emitter_progress(JobProgressEvent {
                    job_id: update.job_id,
                    stage_id: update.stage_id,
                    state: "running".into(),
                    phase: update.phase,
                    completed: update.completed,
                    total: update.total,
                    message: update.message,
                    outputs: Vec::new(),
                    untranslated_count: 0,
                    failure: None,
                    private_mode,
                    stage_order: progress_stage_order.clone(),
                    completed_stages,
                    resumable: false,
                    run_generation,
                });
            }
        });

        let jobs_finish = self.jobs.clone();
        let sqlite_finish = self.sqlite.clone();
        let finish_job_id = job_id.clone();
        let finish_stage_order = stage_order;
        tokio::spawn(async move {
            let outcome = handle.wait().await;
            let _ = progress_handle.await;

            let (completed_stages, resumable) = if private_mode {
                (Vec::new(), false)
            } else {
                let lookup_id = finish_job_id.clone();
                let sqlite = sqlite_finish.clone();
                tokio::task::spawn_blocking(move || {
                    sqlite.list_jobs().ok().and_then(|jobs| {
                        jobs.into_iter()
                            .find(|job| job.id == lookup_id)
                            .map(|job| (job.completed_stages, job.resumable))
                    })
                })
                .await
                .ok()
                .flatten()
                .unwrap_or_else(|| (Vec::new(), false))
            };

            let event = match outcome {
                Ok(result) => {
                    let state = state_label(result.state).to_string();
                    let final_completed_stages = if result.state == JobState::Completed {
                        finish_stage_order.clone()
                    } else {
                        completed_stages
                    };
                    let event = JobProgressEvent {
                        job_id: finish_job_id.clone(),
                        stage_id: state.clone(),
                        state: state.clone(),
                        phase: state.clone(),
                        completed: 1,
                        total: 1,
                        message: None,
                        outputs: result.outputs.clone(),
                        untranslated_count: result.untranslated_count,
                        failure: result.failure.clone(),
                        private_mode,
                        stage_order: finish_stage_order.clone(),
                        completed_stages: final_completed_stages.clone(),
                        resumable,
                        run_generation,
                    };
                    if let Ok(mut guard) = jobs_finish.lock() {
                        if let Some(entry) = guard.get_mut(&finish_job_id) {
                            if entry.summary.run_generation == run_generation {
                                entry.summary.state = state;
                                entry.summary.phase = event.phase.clone();
                                entry.summary.completed = 1;
                                entry.summary.total = 1;
                                entry.summary.outputs = result.outputs;
                                entry.summary.untranslated_count = result.untranslated_count;
                                entry.summary.failure = result.failure;
                                entry.summary.completed_stages = final_completed_stages;
                                entry.summary.resumable = resumable;
                                entry.cancel = None;
                            }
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
                        stage_id: "failed".into(),
                        state: "failed".into(),
                        phase: "failed".into(),
                        completed: 0,
                        total: 1,
                        message: None,
                        outputs: Vec::new(),
                        untranslated_count: 0,
                        failure: Some(message.clone()),
                        private_mode,
                        stage_order: finish_stage_order.clone(),
                        completed_stages: completed_stages.clone(),
                        resumable,
                        run_generation,
                    };
                    if let Ok(mut guard) = jobs_finish.lock() {
                        if let Some(entry) = guard.get_mut(&finish_job_id) {
                            if entry.summary.run_generation == run_generation {
                                entry.summary.state = "failed".into();
                                entry.summary.phase = "failed".into();
                                entry.summary.failure = Some(message);
                                entry.summary.completed_stages = completed_stages;
                                entry.summary.resumable = resumable;
                                entry.cancel = None;
                            }
                        }
                    }
                    event
                }
            };
            emitter(event);
        });

        Ok(initial_summary)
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
            .as_ref()
            .map(|range| ClipRange::new(range.start_ms, range.end_ms))
            .transpose()
            .map_err(|error| error.to_string())?;
        let subtitle_only =
            input.stages.is_empty() && input.subtitle.is_some() && input.mask_regions.is_empty();
        let (request, stage_order_vec, has_video) = if subtitle_only {
            let sub_input = input.subtitle.as_ref().expect("checked is_some");
            let sub_spec = self.build_subtitle_job_spec(&job_id, input.private_mode, sub_input)?;
            let req = build_subtitle_only_job(
                job_id.clone(),
                source_media,
                clip_range,
                input.output_directory.clone(),
                PrivateMode(input.private_mode),
                0,
                sub_spec,
            )
            .map_err(|error| error.to_string())?;
            (req, Vec::new(), false)
        } else {
            let (stage_order, stages) = self.build_stage_specs(&input)?;
            let stage_order_vec = stage_order.stages().to_vec();
            let mut req = build_video_pipeline_job(VideoPipelineJobSpec {
                job_id: job_id.clone(),
                source_media,
                clip_range,
                stage_order,
                stages,
                output_directory: input.output_directory.clone(),
                private_mode: PrivateMode(input.private_mode),
                hardware_tier: input.hardware_tier,
                priority: 0,
            })
            .map_err(|error| error.to_string())?;
            req.set_checkpoint_mode(input.checkpoint_mode);
            if let Some(sub_input) = input.subtitle.as_ref() {
                let sub_spec =
                    self.build_subtitle_job_spec(&job_id, input.private_mode, sub_input)?;
                req = attach_subtitle_pipeline(req, sub_spec).map_err(|error| error.to_string())?;
            }
            (req, stage_order_vec, true)
        };

        let tauri_handle;
        let _rt_guard = match tokio::runtime::Handle::try_current() {
            Ok(_) => None,
            Err(_) => {
                tauri_handle = tauri::async_runtime::handle();
                Some(tauri_handle.inner().enter())
            }
        };

        let (progress_tx, progress_rx) = mpsc::unbounded_channel::<JobProgressUpdate>();
        let _power_guard = self.reserve_job_start()?;
        let handle = self.scheduler.submit_with_options(
            request,
            SubmitOptions {
                final_encode: has_video.then(|| FinalEncodeConfig {
                    codec: input.codec,
                    media_tools: self.media_tools.clone(),
                }),
                progress: Some(progress_tx),
            },
        );

        let initial_summary = JobSummary {
            id: job_id,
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
            untranslated_count: 0,
            private_mode: input.private_mode,
            codec: has_video.then_some(input.codec),
            failure: None,
            stage_order: stage_order_vec,
            completed_stages: Vec::new(),
            resumable: false,
            run_generation: 1,
        };

        let submit_order = self.next_job_order.fetch_add(1, Ordering::Relaxed);
        self.attach_job_runner(initial_summary, submit_order, handle, progress_rx, on_event)
    }

    fn rollback_resume_reservation(
        &self,
        job_id: &str,
        reserved_generation: u64,
        previous: Option<ActiveJob>,
    ) {
        if let Ok(mut guard) = self.jobs.lock() {
            if guard
                .get(job_id)
                .is_some_and(|entry| entry.summary.run_generation == reserved_generation)
            {
                match previous {
                    Some(prev) => {
                        guard.insert(job_id.to_owned(), prev);
                    }
                    None => {
                        guard.remove(job_id);
                    }
                }
            }
        }
    }

    pub fn resume_job<F>(&self, job_id: &str, on_event: F) -> Result<JobSummary, String>
    where
        F: Fn(JobProgressEvent) + Send + Sync + 'static,
    {
        let _power_guard = self.reserve_job_start()?;
        let submit_order = self.next_job_order.fetch_add(1, Ordering::Relaxed);
        // Atomically reserve the job slot and bump run_generation under the jobs mutex
        // so concurrent double-resume calls cannot race past the "running" guard.
        let (previous_entry, next_generation, previous_codec) = {
            let mut guard = self
                .jobs
                .lock()
                .map_err(|_| "job registry lock poisoned".to_string())?;
            let existing = guard.get(job_id).cloned();
            if let Some(entry) = &existing {
                if entry.summary.state == "running" {
                    return Err("Job is already running".into());
                }
                if entry.summary.private_mode {
                    return Err("Private Mode Jobs cannot be resumed".into());
                }
            }
            let prev_gen = existing
                .as_ref()
                .map_or(0, |entry| entry.summary.run_generation);
            let next_gen = prev_gen.saturating_add(1).max(1);
            let prev_codec = existing.as_ref().and_then(|entry| entry.summary.codec);
            let placeholder_summary = match &existing {
                Some(entry) => {
                    let mut summary = entry.summary.clone();
                    summary.state = "running".into();
                    summary.phase = "resuming".into();
                    summary.completed = 0;
                    summary.total = 1;
                    summary.message = Some("resuming from saved checkpoint".into());
                    summary.failure = None;
                    summary.resumable = false;
                    summary.run_generation = next_gen;
                    summary
                }
                None => JobSummary {
                    id: job_id.to_owned(),
                    source_media: String::new(),
                    output_directory: PathBuf::new(),
                    state: "running".into(),
                    phase: "resuming".into(),
                    completed: 0,
                    total: 1,
                    message: Some("resuming from saved checkpoint".into()),
                    outputs: Vec::new(),
                    untranslated_count: 0,
                    private_mode: false,
                    codec: prev_codec,
                    failure: None,
                    stage_order: Vec::new(),
                    completed_stages: Vec::new(),
                    resumable: false,
                    run_generation: next_gen,
                },
            };
            guard.insert(
                job_id.to_owned(),
                ActiveJob {
                    summary: placeholder_summary,
                    cancel: None,
                    submit_order,
                },
            );
            (existing, next_gen, prev_codec)
        };

        let stored = match self
            .sqlite
            .list_jobs()
            .map_err(|error| error.to_string())
            .and_then(|jobs| {
                jobs.into_iter()
                    .find(|job| job.id == job_id)
                    .ok_or_else(|| "Job is not persisted or cannot be resumed".to_string())
            }) {
            Ok(stored) => stored,
            Err(error) => {
                self.rollback_resume_reservation(job_id, next_generation, previous_entry);
                return Err(error);
            }
        };
        if !stored.resumable {
            self.rollback_resume_reservation(job_id, next_generation, previous_entry);
            return Err(format!(
                "Job {} in state '{}' is not resumable",
                stored.id, stored.state
            ));
        }

        let codec = previous_codec
            .or_else(|| parse_nvenc_codec(stored.final_codec.as_deref()))
            .unwrap_or_default();
        let tauri_handle;
        let _rt_guard = match tokio::runtime::Handle::try_current() {
            Ok(_) => None,
            Err(_) => {
                tauri_handle = tauri::async_runtime::handle();
                Some(tauri_handle.inner().enter())
            }
        };

        let (progress_tx, progress_rx) = mpsc::unbounded_channel::<JobProgressUpdate>();
        let handle = match self.scheduler.resume_job(
            job_id,
            SubmitOptions {
                final_encode: Some(FinalEncodeConfig {
                    codec,
                    media_tools: self.media_tools.clone(),
                }),
                progress: Some(progress_tx),
            },
        ) {
            Ok(handle) => handle,
            Err(error) => {
                self.rollback_resume_reservation(job_id, next_generation, previous_entry);
                return Err(error.to_string());
            }
        };

        let initial_summary = JobSummary {
            id: stored.id,
            source_media: stored.source_media.to_string_lossy().into_owned(),
            output_directory: stored.output_directory,
            state: "running".into(),
            phase: "resuming".into(),
            completed: 0,
            total: 1,
            message: Some("resuming from saved checkpoint".into()),
            outputs: Vec::new(),
            untranslated_count: 0,
            private_mode: false,
            codec: Some(codec),
            failure: None,
            stage_order: stored.stage_order,
            completed_stages: stored.completed_stages,
            resumable: false,
            run_generation: next_generation,
        };

        self.attach_job_runner(initial_summary, submit_order, handle, progress_rx, on_event)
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
        let stored_jobs = self.sqlite.list_jobs().map_err(|error| error.to_string())?;
        let stored_index: HashMap<&str, usize> = stored_jobs
            .iter()
            .enumerate()
            .map(|(idx, job)| (job.id.as_str(), idx))
            .collect();

        let mut active_entries: Vec<(u64, JobSummary)> = {
            let guard = self
                .jobs
                .lock()
                .map_err(|_| "job registry lock poisoned".to_string())?;
            guard
                .values()
                .map(|entry| (entry.submit_order, entry.summary.clone()))
                .collect()
        };
        active_entries.sort_by_key(|(order, _)| Reverse(*order));

        let mut combined = Vec::with_capacity(active_entries.len() + stored_jobs.len());
        let mut seen = HashSet::new();
        for (_, mut summary) in active_entries {
            seen.insert(summary.id.clone());
            if summary.state != "running" {
                if let Some(&idx) = stored_index.get(summary.id.as_str()) {
                    let stored = &stored_jobs[idx];
                    summary.completed_stages = stored.completed_stages.clone();
                    summary.resumable = stored.resumable;
                    summary.untranslated_count = stored.untranslated_count;
                    if summary.codec.is_none() {
                        summary.codec = parse_nvenc_codec(stored.final_codec.as_deref());
                    }
                }
            }
            combined.push(summary);
        }
        // Preserve SQLite's ORDER BY rowid DESC deterministic newest-first order.
        for stored in stored_jobs {
            if seen.insert(stored.id.clone()) {
                let codec = parse_nvenc_codec(stored.final_codec.as_deref());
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
                    untranslated_count: stored.untranslated_count,
                    private_mode: stored.private_mode,
                    codec,
                    failure: None,
                    stage_order: stored.stage_order,
                    completed_stages: stored.completed_stages,
                    resumable: stored.resumable,
                    run_generation: 0,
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
                    checkpoint_mode: Default::default(),
                    source_path: source,
                    output_directory: output_dir.clone(),
                    clip_range: None,
                    stages: Vec::new(),
                    hardware_tier: None,
                    mask_regions: vec![[0.5, 0.5, 0.3, 0.2]],
                    crop_padding: 16,
                    codec: NvencCodec::Hevc,
                    private_mode: false,
                    dry_run_inpaint: true,
                    subtitle: None,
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
                    checkpoint_mode: Default::default(),
                    source_path: source,
                    output_directory: output_dir,
                    clip_range: Some(ClipRangeInput {
                        start_ms: 0,
                        end_ms: 1500,
                    }),
                    stages: Vec::new(),
                    hardware_tier: None,
                    mask_regions: vec![[0.5, 0.5, 0.3, 0.2]],
                    crop_padding: 16,
                    codec: NvencCodec::Hevc,
                    private_mode: false,
                    dry_run_inpaint: true,
                    subtitle: None,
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

    struct FailingGpu;
    #[async_trait]
    impl GpuMonitor for FailingGpu {
        async fn available_vram_mb(&self) -> Result<u64, RecoveryError> {
            Err(RecoveryError::QueryFailed)
        }
    }

    fn all_engine_overrides(engines_dir: &Path) -> HashMap<String, EngineCommand> {
        let py = python_for_tests();
        let mut map = HashMap::new();
        for id in [
            WATERMARK_LAMA_ENGINE_ID,
            MOSAIC_KUKKIRI_KIYO_V4_ENGINE_ID,
            UPSCALE_TSPAN_ENGINE_ID,
        ] {
            map.insert(
                id.to_owned(),
                EngineCommand {
                    program: py.clone(),
                    args: vec![engines_dir.join(id).join("entrypoint.py").into_os_string()],
                },
            );
        }
        map
    }

    fn test_runtime(root: &Path) -> AppRuntime {
        let engines = test_engines_dir();
        AppRuntime::new(
            root.join("data"),
            engines.clone(),
            Arc::new(ReadyGpu),
            Arc::new(StubUv),
            MediaTools::default(),
            None,
        )
        .unwrap()
        .with_engine_command_overrides(all_engine_overrides(&engines))
    }

    #[test]
    fn private_approval_is_origin_bound_and_consumed_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        runtime.engine_command_overrides.insert(
            STT_KOTOBA_WHISPER_ENGINE_ID.into(),
            EngineCommand {
                program: "python".into(),
                args: vec![],
            },
        );
        runtime
            .save_translation_profile(SaveTranslationProfileInput {
                id: Some("remote".into()),
                name: "fixture".into(),
                base_url: "https://B.invalid:443/v1".into(),
                model: "fixture".into(),
                is_local: false,
                api_key: None,
                clear_api_key: false,
            })
            .unwrap();
        let mut input: SubtitleJobInput = serde_json::from_value(serde_json::json!({
            "stt_engine_id": STT_KOTOBA_WHISPER_ENGINE_ID, "remote_profile_id":"remote",
            "approve_private_remote":true, "private_remote_approval_id":Uuid::new_v4().to_string()
        }))
        .unwrap();
        for origin in [
            None,
            Some("https://a.invalid"),
            Some("https://b.invalid:444"),
        ] {
            input.approved_private_remote_origin = origin.map(str::to_owned);
            assert!(
                matches!(runtime.build_subtitle_job_spec("one",true,&input),Err(e) if e.contains("origin"))
            );
        }
        input.approved_private_remote_origin = Some("https://b.invalid".into());
        let first = runtime
            .build_subtitle_job_spec("one", true, &input)
            .unwrap();
        assert!(first.translation.unwrap().approval.is_some());
        assert!(
            matches!(runtime.build_subtitle_job_spec("two",true,&input),Err(e) if e.contains("consumed"))
        );
        input.approve_private_remote = false;
        assert!(runtime
            .build_subtitle_job_spec("two", true, &input)
            .unwrap()
            .translation
            .unwrap()
            .approval
            .is_none());
    }

    #[test]
    fn power_checks_current_queue_success_and_global_activity() {
        let job = |id: &str, state: &str| JobSummary {
            id: id.into(),
            state: state.into(),
            source_media: String::new(),
            output_directory: PathBuf::new(),
            phase: String::new(),
            completed: 1,
            total: 1,
            message: None,
            outputs: vec![],
            untranslated_count: 0,
            private_mode: false,
            codec: None,
            failure: None,
            stage_order: vec![],
            completed_stages: vec![],
            resumable: false,
            run_generation: 1,
        };
        let ids = ["current".to_owned()];
        let mut jobs = [job("old", "failed"), job("current", "completed")];
        assert!(!queue_blocks_power(&jobs, &ids, true));
        for state in ["failed", "cancelled", "interrupted"] {
            jobs[1].state = state.into();
            assert!(queue_blocks_power(&jobs, &ids, true));
            assert!(!queue_blocks_power(&jobs, &ids, false));
        }
        jobs[0].state = "running".into();
        assert!(queue_blocks_power(&jobs, &ids, false));
    }

    #[tokio::test]
    async fn countdown_delivery_failure_releases_reservation_without_executing() {
        use hinomo_runtime::power::RecordingPowerExecutor;
        let dir = tempfile::tempdir().unwrap();
        let runtime = Arc::new(test_runtime(dir.path()));
        let recorder = Arc::new(RecordingPowerExecutor::default());
        let request = |grace_seconds| SchedulePowerActionInput {
            action: PowerAction::Sleep,
            grace_seconds,
            only_if_all_succeeded: false,
            tracked_job_ids: vec![],
        };
        let result = runtime.schedule_with_executor(
            request(0),
            |_| Err("listener unavailable".into()),
            recorder.clone(),
        );
        assert!(matches!(result, Err(e) if e == "listener unavailable"));
        assert!(matches!(*runtime.lock_power().unwrap(), PowerState::Idle));
        assert!(recorder.0.lock().unwrap().is_empty());

        for grace in [60, 1] {
            let (tx, mut rx) = mpsc::unbounded_channel();
            let scheduled = runtime
                .schedule_with_executor(
                    request(grace),
                    move |event| {
                        if event.status == "countdown" && event.remaining_seconds < grace {
                            return Err("delivery failed".into());
                        }
                        tx.send(event).map_err(|e| e.to_string())
                    },
                    recorder.clone(),
                )
                .unwrap();
            assert!(scheduled.scheduled);
            assert_eq!(rx.recv().await.unwrap().remaining_seconds, grace);
            let terminal = tokio::time::timeout(Duration::from_secs(5), rx.recv())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(terminal.status, "skipped");
            assert_eq!(terminal.message.as_deref(), Some("delivery failed"));
            assert!(matches!(*runtime.lock_power().unwrap(), PowerState::Idle));
            assert!(recorder.0.lock().unwrap().is_empty());
        }
    }

    #[tokio::test]
    async fn power_guard_and_countdown_events() {
        use hinomo_runtime::power::RecordingPowerExecutor;
        let dir = tempfile::tempdir().unwrap();
        let runtime = Arc::new(test_runtime(dir.path()));
        let recorder = Arc::new(RecordingPowerExecutor::default());
        let (tx, mut rx) = mpsc::unbounded_channel();
        let schedule = |seconds, action| {
            let tx = tx.clone();
            runtime
                .schedule_with_executor(
                    SchedulePowerActionInput {
                        action,
                        grace_seconds: seconds,
                        only_if_all_succeeded: false,
                        tracked_job_ids: vec![],
                    },
                    move |event| tx.send(event.status).map_err(|e| e.to_string()),
                    recorder.clone(),
                )
                .unwrap()
        };
        let defaults: SchedulePowerActionInput =
            serde_json::from_str(r#"{"action":"sleep"}"#).unwrap();
        assert!(defaults.only_if_all_succeeded);
        assert_eq!(defaults.grace_seconds, 60);
        let mut installing = false;
        let result = runtime
            .install_engine(WATERMARK_LAMA_ENGINE_ID.to_owned(), true, |_| {
                installing = true;
                assert!(!schedule(0, PowerAction::Sleep).scheduled);
            })
            .await;
        assert!(installing && result.is_err());
        assert_eq!(rx.recv().await.unwrap(), "skipped");
        assert!(recorder.0.lock().unwrap().is_empty());
        assert!(!schedule(0, PowerAction::None).scheduled);
        assert_eq!(rx.recv().await.unwrap(), "skipped");
        assert!(schedule(60, PowerAction::Shutdown).scheduled);
        assert_eq!(rx.recv().await.unwrap(), "countdown");
        assert!(runtime.cancel_power_action().unwrap());
        assert_eq!(rx.recv().await.unwrap(), "cancelled");
        assert!(!runtime.cancel_power_action().unwrap());
        assert!(schedule(0, PowerAction::Sleep).scheduled);
        assert_eq!(rx.recv().await.unwrap(), "countdown");
        assert_eq!(rx.recv().await.unwrap(), "executed");
        assert!(schedule(60, PowerAction::Shutdown).scheduled);
        assert_eq!(rx.recv().await.unwrap(), "countdown");
        drop(runtime.reserve_job_start().unwrap());
        assert_eq!(rx.recv().await.unwrap(), "cancelled");
        assert_eq!(*recorder.0.lock().unwrap(), [PowerAction::Sleep]);

        struct FailingPower;
        #[async_trait]
        impl PowerExecutor for FailingPower {
            async fn execute(&self, _: PowerAction) -> std::io::Result<()> {
                Err(std::io::Error::other("test failure"))
            }
        }
        runtime
            .schedule_with_executor(
                SchedulePowerActionInput {
                    grace_seconds: 0,
                    only_if_all_succeeded: false,
                    ..defaults
                },
                move |event| tx.send(event.status).map_err(|e| e.to_string()),
                Arc::new(FailingPower),
            )
            .unwrap();
        assert_eq!(rx.recv().await.unwrap(), "countdown");
        assert_eq!(rx.recv().await.unwrap(), "failed");
    }

    #[test]
    fn propainter_auto_requires_targets_or_manual_mask() {
        let dir = tempfile::tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        runtime.engine_command_overrides.insert(
            WATERMARK_PROPAINTERX_ENGINE_ID.into(),
            EngineCommand {
                program: "python".into(),
                args: vec![],
            },
        );
        for backend in [None, Some("auto"), Some("florence2")] {
            let check = |manual: bool, texts: Vec<&str>, prompts: Vec<&str>| {
                let mut cfg =
                    serde_json::json!({"enabled":true,"target_texts":texts,"prompts":prompts});
                if let Some(name) = backend {
                    cfg["backend"] = name.into();
                }
                let masks = if manual {
                    vec![[0.1, 0.1, 0.2, 0.2]]
                } else {
                    vec![]
                };
                let stages = serde_json::from_value(serde_json::json!([{
                    "stage":"watermark_removal","engine_id":"watermark-propainterx",
                    "auto_detect":cfg,"mask_regions":masks
                }]))
                .unwrap();
                runtime.video_specs(stages, None)
            };
            for empty in [vec![], vec!["  "]] {
                assert!(
                    matches!(check(false,empty.clone(),empty),Err(e) if e.contains("INVALID_INPUT"))
                );
            }
            assert!(check(true, vec![], vec![]).is_ok());
            assert!(check(false, vec!["logo"], vec![]).is_ok());
            assert!(check(false, vec![], vec!["logo"]).is_ok());
        }
    }

    #[test]
    fn audit_major_ocr_requires_explicit_text_targets() {
        let dir = tempfile::tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        runtime.engine_command_overrides.insert(
            WATERMARK_PROPAINTERX_ENGINE_ID.into(),
            EngineCommand {
                program: "python".into(),
                args: vec![],
            },
        );
        for targets in [
            serde_json::json!([]),
            serde_json::json!([" "]),
            serde_json::json!(["logo"]),
        ] {
            let stages = serde_json::from_value(serde_json::json!([{
                "stage":"watermark_removal","engine_id":"watermark-propainterx",
                "auto_detect":{"enabled":true,"backend":"ocr","prompts":["logo"],"target_texts":targets}
            }])).unwrap();
            let result = runtime.video_specs(stages, None);
            if targets == serde_json::json!(["logo"]) {
                assert!(result.is_ok());
            } else {
                assert!(matches!(result,Err(e) if e.contains("target_texts")));
            }
        }
    }

    #[test]
    fn audit_major_preview_and_job_share_tier_params() {
        let dir = tempfile::tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        for (id, tier, expected) in [
            (
                WATERMARK_PROPAINTERX_ENGINE_ID,
                HardwareTier::Gb8,
                serde_json::json!({"neighbor_length":6,"subvideo_length":40,"crop_padding":32}),
            ),
            (
                WATERMARK_DIFFUERASER_ENGINE_ID,
                HardwareTier::Gb12,
                serde_json::json!({"chunk_frames":12,"max_img_size":840}),
            ),
            (
                UPSCALE_FLASHVSR_PLUS_ENGINE_ID,
                HardwareTier::Gb8,
                serde_json::json!({"tile_size":256,"tile_overlap":64}),
            ),
            (
                MOSAIC_KUKKIRI_KIYO_V4_ENGINE_ID,
                HardwareTier::Gb8,
                serde_json::json!({"model":"kiyo-v4","sensitivity":"high"}),
            ),
        ] {
            runtime.engine_command_overrides.insert(
                id.into(),
                EngineCommand {
                    program: "python".into(),
                    args: vec![],
                },
            );
            let stage = runtime.catalog.get(id).unwrap().stage;
            let input: SubmitJobInput = serde_json::from_value(serde_json::json!({
                "source_path":"input.mp4","output_directory":"out","hardware_tier":tier,
                "stages":[{"stage":stage,"engine_id":id,"mask_regions":[[0.1,0.1,0.2,0.2]]}]
            }))
            .unwrap();
            let (_, preview) = runtime
                .video_specs(input.stages.clone(), Some(tier))
                .unwrap();
            let (stage_order, stages) = runtime.build_stage_specs(&input).unwrap();
            let job = build_video_pipeline_job(VideoPipelineJobSpec {
                job_id: "fixture".into(),
                source_media: SourceMedia::new(input.source_path).unwrap(),
                clip_range: None,
                stage_order,
                stages,
                output_directory: input.output_directory,
                private_mode: PrivateMode(false),
                hardware_tier: Some(tier),
                priority: 0,
            })
            .unwrap();
            assert_eq!(preview[0].params, job.stages[0].params, "{id}");
            for (key, value) in expected.as_object().unwrap() {
                assert_eq!(&preview[0].params[key], value, "{id}: {key}");
            }
        }
    }

    #[test]
    fn new_stage_params_and_checkpoint_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let mut runtime = test_runtime(dir.path());
        for id in [
            WATERMARK_PROPAINTERX_ENGINE_ID,
            UPSCALE_FLASHVSR_PLUS_ENGINE_ID,
        ] {
            runtime.engine_command_overrides.insert(
                id.into(),
                EngineCommand {
                    program: "python".into(),
                    args: vec![],
                },
            );
        }
        let input:SubmitJobInput=serde_json::from_value(serde_json::json!({
 "source_path":"input.mp4","output_directory":"out",
 "stages":[{"stage":"watermark_removal","engine_id":"watermark-propainterx","auto_detect":{"enabled":true,"prompts":["logo"]},"keep_zones":[[0.1,0.1,0.2,0.2]],"neighbor_length":8,"fp16":false},
 {"stage":"upscaling","engine_id":"upscale-flashvsr-plus","mode":"tiny","sparse_ratio":1.5,"color_fix":false}]
 })).unwrap();
        assert_eq!(input.checkpoint_mode, CheckpointMode::LosslessFfv1);
        let (_, stages) = runtime.build_stage_specs(&input).unwrap();
        assert_eq!(stages[0].params["neighbor_length"], 8);
        assert_eq!(stages[0].params["fp16"], false);
        assert_eq!(stages[0].params["auto_detect"]["enabled"], true);
        assert_eq!(stages[0].params["keep_zones"][0][0], 0.1);
        assert_eq!(stages[1].params["sparse_ratio"], 1.5);
        assert_eq!(stages[1].params["color_fix"], false);
        for overlap in [64, 128] {
            let mut job = input.clone();
            job.hardware_tier = Some(HardwareTier::Gb8);
            job.stages = serde_json::from_value(serde_json::json!([{
                "stage":"upscaling","engine_id":"upscale-flashvsr-plus","tile_overlap":overlap
            }]))
            .unwrap();
            let preview = runtime.video_specs(job.stages.clone(), job.hardware_tier);
            let actual = runtime.build_stage_specs(&job);
            if overlap == 128 {
                assert!(preview.is_err() && actual.is_err());
            } else {
                let params = &preview.unwrap().1[0].params;
                assert_eq!(params, &actual.unwrap().1[0].params);
                assert_eq!(params["tile_size"], 256);
                assert_eq!(params["tile_overlap"], 64);
            }
        }
        for invalid in [
            serde_json::json!({"stage":"upscaling","engine_id":"upscale-flashvsr-plus","tile_size":128,"tile_overlap":64}),
            serde_json::json!({"stage":"upscaling","engine_id":"upscale-flashvsr-plus","mode":"bad"}),
            serde_json::json!({"stage":"watermark_removal","engine_id":"watermark-propainterx","auto_detect":{"enabled":true,"prompts":["logo"]},"neighbor_length":1}),
            serde_json::json!({"stage":"watermark_removal","engine_id":"watermark-propainterx","auto_detect":true}),
        ] {
            let mut request = input.clone();
            request.stages = vec![serde_json::from_value(invalid).unwrap()];
            assert!(runtime.build_stage_specs(&request).is_err());
        }
    }

    #[tokio::test]
    async fn preview_applies_clip_once_and_runs_both_stages() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = Arc::new(test_runtime(dir.path()));
        let source = dir.path().join("clip.mp4");
        make_test_video(&source, 3);
        let input:PreviewSampleInput=serde_json::from_value(serde_json::json!({
 "source_path":source,"start_ms":1500,"end_ms":2500,"frame_samples":2,
 "stages":[{"stage":"watermark_removal","mask_regions":[[0.1,0.1,0.2,0.2]],"dry_run_inpaint":true},
 {"stage":"upscaling","scale":2,"dry_run_upscale":true}]
 })).unwrap();
        let recorder = Arc::new(hinomo_runtime::power::RecordingPowerExecutor::default());
        let (tx, mut rx) = mpsc::unbounded_channel();
        let schedule = |seconds| {
            let tx = tx.clone();
            runtime
                .schedule_with_executor(
                    SchedulePowerActionInput {
                        action: PowerAction::Sleep,
                        grace_seconds: seconds,
                        only_if_all_succeeded: false,
                        tracked_job_ids: vec![],
                    },
                    move |event| tx.send(event.status).map_err(|e| e.to_string()),
                    recorder.clone(),
                )
                .unwrap()
        };
        assert!(schedule(60).scheduled);
        assert_eq!(rx.recv().await.unwrap(), "countdown");
        let preview = runtime.run_preview_sample(input);
        tokio::pin!(preview);
        tokio::select! {
            biased;
            result = &mut preview => panic!("preview finished synchronously: {result:?}"),
            _ = std::future::ready(()) => {}
        }
        assert_eq!(rx.recv().await.unwrap(), "cancelled");
        assert!(!schedule(0).scheduled);
        assert_eq!(rx.recv().await.unwrap(), "skipped");
        let preview = preview.await.unwrap();
        assert!(recorder.0.lock().unwrap().is_empty());
        assert_eq!((preview.width, preview.height), (320, 240));
        assert_eq!(preview.frames.len(), 2);
        assert_eq!(preview.frames[0].timestamp_ms, 1500);
        for frame in preview.frames {
            assert!(frame.before_data_url.starts_with("data:image/png;base64,"));
            assert!(frame.after_data_url.starts_with("data:image/png;base64,"));
        }
    }

    #[tokio::test]
    async fn detect_hardware_tier_returns_presets_and_safe_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = AppRuntime::new(
            dir.path().join("data-ok"),
            test_engines_dir(),
            Arc::new(ReadyGpu),
            Arc::new(StubUv),
            MediaTools::default(),
            None,
        )
        .unwrap();
        let detected = runtime.detect_hardware_tier().await;
        let resources = runtime.get_system_resources().await;
        assert_eq!(resources.total_vram_mb, 16384);
        assert_eq!(resources.tier, HardwareTier::Gb16);
        assert!(resources.total_ram_gb > 0);
        assert!(detected.detected);
        assert_eq!(detected.tier, HardwareTier::Gb16);
        assert_eq!(detected.tier_key, "tier_16gb");
        assert_eq!(detected.total_vram_mb, 16384);
        assert_eq!(
            detected.recommended_params[WATERMARK_LAMA_ENGINE_ID]["crop_padding"],
            64
        );
        assert_eq!(
            detected.recommended_params[UPSCALE_TSPAN_ENGINE_ID]["tile_size"],
            512
        );
        assert_eq!(
            detected.recommended_params["upscale-seedvr2-3b"]["batch_size"],
            5
        );

        let fallback_runtime = AppRuntime::new(
            dir.path().join("data-fail"),
            test_engines_dir(),
            Arc::new(FailingGpu),
            Arc::new(StubUv),
            MediaTools::default(),
            None,
        )
        .unwrap();
        let fallback = fallback_runtime.detect_hardware_tier().await;
        assert!(!fallback.detected);
        assert_eq!(fallback.tier, HardwareTier::Below8Gb);
        assert_eq!(
            fallback.recommended_params[UPSCALE_TSPAN_ENGINE_ID]["tile_size"],
            256
        );
    }

    #[tokio::test]
    async fn multistage_submit_job_runs_default_and_custom_stage_orders() {
        if !lama_deps_available() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.mp4");
        let output_dir = dir.path().join("outputs");
        fs::create_dir(&output_dir).unwrap();
        make_test_video(&source, 2);

        let engines_dir = test_engines_dir();
        let runtime = AppRuntime::new(
            dir.path().join("data"),
            engines_dir.clone(),
            Arc::new(ReadyGpu),
            Arc::new(StubUv),
            MediaTools::default(),
            None,
        )
        .unwrap()
        .with_engine_command_overrides(all_engine_overrides(&engines_dir));

        // 1) Default 3-stage order: Watermark -> Mosaic -> Upscale (2x => 320x240)
        let (tx1, mut rx1) = mpsc::unbounded_channel();
        let submitted1 = runtime
            .submit_job(
                SubmitJobInput {
                    checkpoint_mode: Default::default(),
                    source_path: source.clone(),
                    output_directory: output_dir.clone(),
                    clip_range: Some(ClipRangeInput {
                        start_ms: 0,
                        end_ms: 1000,
                    }),
                    stages: vec![
                        VideoStageInput::WatermarkRemoval {
                            keep_zones: Default::default(),
                            auto_detect: Default::default(),
                            neighbor_length: Default::default(),
                            ref_stride: Default::default(),
                            subvideo_length: Default::default(),
                            raft_iter: Default::default(),
                            mask_dilation: Default::default(),
                            fp16: Default::default(),
                            engine_id: WATERMARK_LAMA_ENGINE_ID.into(),
                            mask_regions: vec![[0.5, 0.5, 0.3, 0.2]],
                            crop_padding: Some(16),
                            chunk_frames: None,
                            max_img_size: None,
                            num_inference_steps: None,
                            model_path: None,
                            dry_run_inpaint: true,
                        },
                        VideoStageInput::MosaicRestoration {
                            engine_id: MOSAIC_KUKKIRI_KIYO_V4_ENGINE_ID.into(),
                            model: Some("kiyo-v4".into()),
                            sensitivity: Some("high".into()),
                            staged_mode: None,
                            staged_passes: None,
                            min_free_vram_mb: None,
                            skip_check: false,
                            dry_run_restore: true,
                        },
                        VideoStageInput::Upscaling {
                            mode: Default::default(),
                            sparse_ratio: Default::default(),
                            local_range: Default::default(),
                            color_fix: Default::default(),
                            engine_id: UPSCALE_TSPAN_ENGINE_ID.into(),
                            scale: Some(2),
                            tile_size: Some(512),
                            tile_overlap: Some(32),
                            precision: None,
                            attention: None,
                            color_correction: None,
                            vae_encode_tile_size: None,
                            vae_decode_tile_size: None,
                            vae_overlap: None,
                            batch_size: None,
                            blocks_to_swap: None,
                            model_path: None,
                            dry_run_upscale: true,
                        },
                    ],
                    hardware_tier: Some(HardwareTier::Gb16),
                    mask_regions: Vec::new(),
                    crop_padding: 64,
                    codec: NvencCodec::Hevc,
                    private_mode: false,
                    dry_run_inpaint: false,
                    subtitle: None,
                },
                move |event| {
                    let _ = tx1.send(event);
                },
            )
            .unwrap();
        assert_eq!(
            submitted1.stage_order,
            vec![
                Stage::WatermarkRemoval,
                Stage::MosaicRestoration,
                Stage::Upscaling
            ]
        );

        let mut events1 = Vec::new();
        while let Some(event) = tokio::time::timeout(Duration::from_secs(60), rx1.recv())
            .await
            .expect("timed out waiting for 3-stage job")
        {
            events1.push(event);
        }
        let terminal1 = events1.last().unwrap();
        assert_eq!(terminal1.state, "completed", "{terminal1:?}");
        assert_eq!(terminal1.completed_stages, submitted1.stage_order);
        assert!(!terminal1.resumable);
        let info1 = MediaTools::default()
            .probe(&terminal1.outputs[0].path)
            .unwrap();
        assert_eq!((info1.width, info1.height), (320, 240));
        assert_eq!(info1.audio_codecs, vec!["aac"]);

        // 2) Custom 2-stage order: Upscale -> Mosaic (no watermark stage)
        let (tx2, mut rx2) = mpsc::unbounded_channel();
        let submitted2 = runtime
            .submit_job(
                SubmitJobInput {
                    checkpoint_mode: Default::default(),
                    source_path: source,
                    output_directory: output_dir,
                    clip_range: Some(ClipRangeInput {
                        start_ms: 0,
                        end_ms: 1000,
                    }),
                    stages: vec![
                        VideoStageInput::Upscaling {
                            mode: Default::default(),
                            sparse_ratio: Default::default(),
                            local_range: Default::default(),
                            color_fix: Default::default(),
                            engine_id: UPSCALE_TSPAN_ENGINE_ID.into(),
                            scale: Some(2),
                            tile_size: Some(256),
                            tile_overlap: Some(32),
                            precision: None,
                            attention: None,
                            color_correction: None,
                            vae_encode_tile_size: None,
                            vae_decode_tile_size: None,
                            vae_overlap: None,
                            batch_size: None,
                            blocks_to_swap: None,
                            model_path: None,
                            dry_run_upscale: true,
                        },
                        VideoStageInput::MosaicRestoration {
                            engine_id: MOSAIC_KUKKIRI_KIYO_V4_ENGINE_ID.into(),
                            model: Some("kiyo-v4".into()),
                            sensitivity: Some("medium".into()),
                            staged_mode: None,
                            staged_passes: None,
                            min_free_vram_mb: None,
                            skip_check: false,
                            dry_run_restore: true,
                        },
                    ],
                    hardware_tier: Some(HardwareTier::Gb8),
                    mask_regions: Vec::new(),
                    crop_padding: 32,
                    codec: NvencCodec::Hevc,
                    private_mode: false,
                    dry_run_inpaint: false,
                    subtitle: None,
                },
                move |event| {
                    let _ = tx2.send(event);
                },
            )
            .unwrap();
        assert_eq!(
            submitted2.stage_order,
            vec![Stage::Upscaling, Stage::MosaicRestoration]
        );
        let mut stage_ids = Vec::new();
        let mut terminal2 = None;
        while let Some(event) = tokio::time::timeout(Duration::from_secs(60), rx2.recv())
            .await
            .expect("timed out waiting for custom order job")
        {
            if event.phase == "stage" && stage_ids.last() != Some(&event.stage_id) {
                stage_ids.push(event.stage_id.clone());
            }
            if event.state != "running" {
                terminal2 = Some(event);
            }
        }
        assert_eq!(stage_ids, vec!["upscaling", "mosaic-restoration"]);
        let terminal2 = terminal2.unwrap();
        assert_eq!(terminal2.state, "completed");
        let info2 = MediaTools::default()
            .probe(&terminal2.outputs[0].path)
            .unwrap();
        assert_eq!((info2.width, info2.height), (320, 240));
    }

    #[tokio::test]
    async fn resume_job_skips_completed_stage_one_and_drains_progress() {
        verify_resume_checkpoint(CheckpointMode::LosslessFfv1, "ffv1").await;
    }
    #[tokio::test]
    async fn resume_reuses_nvenc_checkpoint() {
        verify_resume_checkpoint(CheckpointMode::NearLosslessNvenc, "hevc").await;
    }

    async fn verify_resume_checkpoint(checkpoint_mode: CheckpointMode, codec: &str) {
        if !lama_deps_available() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.mp4");
        let output_dir = dir.path().join("outputs");
        fs::create_dir(&output_dir).unwrap();
        make_test_video(&source, 2);

        let engines_dir = test_engines_dir();
        let stage1_log = dir.path().join("stage1_calls.log");
        let stage1_wrapper = dir.path().join("stage1_wrapper.py");
        fs::write(
            &stage1_wrapper,
            format!(
                r#"
import runpy
from pathlib import Path
with Path({log:?}).open("a", encoding="utf-8") as handle:
    handle.write("run\n")
runpy.run_path({target:?}, run_name="__main__")
"#,
                log = stage1_log.to_string_lossy(),
                target = engines_dir
                    .join("watermark-lama")
                    .join("entrypoint.py")
                    .to_string_lossy(),
            ),
        )
        .unwrap();

        let stage2_flag = dir.path().join("fail_stage2.flag");
        fs::write(&stage2_flag, b"fail-once").unwrap();
        let stage2_wrapper = dir.path().join("stage2_wrapper.py");
        fs::write(
            &stage2_wrapper,
            format!(
                r#"
import runpy, sys
from pathlib import Path
if Path({flag:?}).exists():
    sys.path.insert(0, {sdk:?})
    import hinomo_ipc
    session = hinomo_ipc.EngineSession()
    session.receive_run()
    session.emit("ready")
    session.error("ENGINE_CRASH", "injected stage 2 failure")
    raise SystemExit(1)
runpy.run_path({target:?}, run_name="__main__")
"#,
                flag = stage2_flag.to_string_lossy(),
                sdk = engines_dir.join("sdk").to_string_lossy(),
                target = engines_dir
                    .join("mosaic-kukkiri-kiyo-v4")
                    .join("entrypoint.py")
                    .to_string_lossy(),
            ),
        )
        .unwrap();

        let mut overrides = all_engine_overrides(&engines_dir);
        overrides.insert(
            WATERMARK_LAMA_ENGINE_ID.into(),
            EngineCommand {
                program: python_for_tests(),
                args: vec![stage1_wrapper.into_os_string()],
            },
        );
        overrides.insert(
            MOSAIC_KUKKIRI_KIYO_V4_ENGINE_ID.into(),
            EngineCommand {
                program: python_for_tests(),
                args: vec![stage2_wrapper.into_os_string()],
            },
        );

        let runtime = AppRuntime::new(
            dir.path().join("data"),
            engines_dir,
            Arc::new(ReadyGpu),
            Arc::new(StubUv),
            MediaTools::default(),
            None,
        )
        .unwrap()
        .with_engine_command_overrides(overrides);

        // First run: Stage 1 completes, Stage 2 fails.
        let (tx1, mut rx1) = mpsc::unbounded_channel();
        let submitted = runtime
            .submit_job(
                SubmitJobInput {
                    checkpoint_mode,
                    source_path: source,
                    output_directory: output_dir,
                    clip_range: Some(ClipRangeInput {
                        start_ms: 0,
                        end_ms: 1000,
                    }),
                    stages: vec![
                        VideoStageInput::WatermarkRemoval {
                            keep_zones: Default::default(),
                            auto_detect: Default::default(),
                            neighbor_length: Default::default(),
                            ref_stride: Default::default(),
                            subvideo_length: Default::default(),
                            raft_iter: Default::default(),
                            mask_dilation: Default::default(),
                            fp16: Default::default(),
                            engine_id: WATERMARK_LAMA_ENGINE_ID.into(),
                            mask_regions: vec![[0.5, 0.5, 0.3, 0.2]],
                            crop_padding: Some(16),
                            chunk_frames: None,
                            max_img_size: None,
                            num_inference_steps: None,
                            model_path: None,
                            dry_run_inpaint: true,
                        },
                        VideoStageInput::MosaicRestoration {
                            engine_id: MOSAIC_KUKKIRI_KIYO_V4_ENGINE_ID.into(),
                            model: Some("kiyo-v4".into()),
                            sensitivity: Some("high".into()),
                            staged_mode: None,
                            staged_passes: None,
                            min_free_vram_mb: None,
                            skip_check: false,
                            dry_run_restore: true,
                        },
                        VideoStageInput::Upscaling {
                            mode: Default::default(),
                            sparse_ratio: Default::default(),
                            local_range: Default::default(),
                            color_fix: Default::default(),
                            engine_id: UPSCALE_TSPAN_ENGINE_ID.into(),
                            scale: Some(2),
                            tile_size: Some(512),
                            tile_overlap: Some(32),
                            precision: None,
                            attention: None,
                            color_correction: None,
                            vae_encode_tile_size: None,
                            vae_decode_tile_size: None,
                            vae_overlap: None,
                            batch_size: None,
                            blocks_to_swap: None,
                            model_path: None,
                            dry_run_upscale: true,
                        },
                    ],
                    hardware_tier: Some(HardwareTier::Gb16),
                    mask_regions: Vec::new(),
                    crop_padding: 64,
                    codec: NvencCodec::Hevc,
                    private_mode: false,
                    dry_run_inpaint: false,
                    subtitle: None,
                },
                move |event| {
                    let _ = tx1.send(event);
                },
            )
            .unwrap();
        assert_eq!(submitted.run_generation, 1);

        let mut first_events = Vec::new();
        while let Some(event) = tokio::time::timeout(Duration::from_secs(60), rx1.recv())
            .await
            .expect("timed out waiting for failed job")
        {
            first_events.push(event);
        }
        let first_terminal = first_events.last().unwrap();
        assert_eq!(first_terminal.state, "failed");
        assert_eq!(
            first_terminal.completed_stages,
            vec![Stage::WatermarkRemoval]
        );
        assert!(first_terminal.resumable);
        assert_eq!(fs::read_to_string(&stage1_log).unwrap().lines().count(), 1);

        let checkpoints = runtime.sqlite.checkpoints(&submitted.id).unwrap();
        assert_eq!(
            MediaTools::default()
                .probe(&checkpoints[0].path)
                .unwrap()
                .video_codec,
            codec
        );
        assert!(runtime
            .power_blocked(true, std::slice::from_ref(&submitted.id))
            .unwrap());
        assert!(!runtime.power_blocked(false, &[]).unwrap());
        let listed_failed = runtime.list_jobs().unwrap();
        let failed_summary = listed_failed
            .iter()
            .find(|job| job.id == submitted.id)
            .unwrap();
        assert_eq!(failed_summary.state, "failed");
        assert!(failed_summary.resumable);
        assert_eq!(
            failed_summary.completed_stages,
            vec![Stage::WatermarkRemoval]
        );

        // Clear Stage 2 sentinel and resume via AppRuntime::resume_job.
        fs::remove_file(&stage2_flag).unwrap();
        let (tx2, mut rx2) = mpsc::unbounded_channel();
        let resumed_summary = runtime
            .resume_job(&submitted.id, move |event| {
                let _ = tx2.send(event);
            })
            .unwrap();
        assert_eq!(resumed_summary.id, submitted.id);
        assert_eq!(resumed_summary.state, "running");
        assert_eq!(resumed_summary.run_generation, 2);

        let mut resumed_events = Vec::new();
        while let Some(event) = tokio::time::timeout(Duration::from_secs(60), rx2.recv())
            .await
            .expect("timed out waiting for resumed job")
        {
            resumed_events.push(event);
        }
        assert!(resumed_events.iter().all(|event| event.run_generation == 2));
        let terminal_idx = resumed_events
            .iter()
            .position(|event| event.state != "running")
            .expect("expected terminal event after resume");
        assert_eq!(
            terminal_idx,
            resumed_events.len() - 1,
            "progress events must fully drain before terminal event: {resumed_events:?}"
        );
        assert!(resumed_events.iter().any(
            |event| event.phase == "checkpoint_reused" && event.stage_id == "watermark-removal"
        ));

        let terminal = &resumed_events[terminal_idx];
        assert_eq!(terminal.state, "completed");
        assert!(!terminal.resumable);
        assert_eq!(terminal.outputs.len(), 1);
        assert_eq!(
            fs::read_to_string(&stage1_log).unwrap().lines().count(),
            1,
            "Stage 1 must NOT be re-executed when resuming from checkpoint"
        );

        let info = MediaTools::default()
            .probe(&terminal.outputs[0].path)
            .unwrap();
        assert_eq!((info.width, info.height), (320, 240));
        assert_eq!(info.audio_codecs, vec!["aac"]);

        let listed_done = runtime.list_jobs().unwrap();
        let done_summary = listed_done
            .iter()
            .find(|job| job.id == submitted.id)
            .unwrap();
        assert_eq!(done_summary.state, "completed");
        assert!(!done_summary.resumable);

        // Completed or unknown jobs cannot be resumed.
        assert!(runtime.resume_job(&submitted.id, |_| {}).is_err());
        assert!(runtime.resume_job("nonexistent-job", |_| {}).is_err());
    }

    #[tokio::test]
    async fn major_1_app_runtime_concurrent_double_resume_prevents_state_corruption_and_keeps_cancel_working(
    ) {
        if !lama_deps_available() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("long.mp4");
        let output_dir = dir.path().join("outputs");
        fs::create_dir(&output_dir).unwrap();
        make_test_video(&source, 15);

        let engines_dir = test_engines_dir();
        let stage2_flag = dir.path().join("fail_stage2.flag");
        fs::write(&stage2_flag, b"fail").unwrap();
        let stage2_wrapper = dir.path().join("stage2_race_wrapper.py");
        fs::write(
            &stage2_wrapper,
            format!(
                r#"
import runpy, sys
from pathlib import Path
if Path({flag:?}).exists():
    sys.path.insert(0, {sdk:?})
    import hinomo_ipc
    session = hinomo_ipc.EngineSession()
    session.receive_run()
    session.emit("ready")
    session.error("ENGINE_CRASH", "injected stage 2 failure")
    raise SystemExit(1)
runpy.run_path({target:?}, run_name="__main__")
"#,
                flag = stage2_flag.to_string_lossy(),
                sdk = engines_dir.join("sdk").to_string_lossy(),
                target = engines_dir
                    .join("mosaic-kukkiri-kiyo-v4")
                    .join("entrypoint.py")
                    .to_string_lossy(),
            ),
        )
        .unwrap();

        let mut overrides = all_engine_overrides(&engines_dir);
        overrides.insert(
            MOSAIC_KUKKIRI_KIYO_V4_ENGINE_ID.into(),
            EngineCommand {
                program: python_for_tests(),
                args: vec![stage2_wrapper.into_os_string()],
            },
        );

        let runtime = Arc::new(
            AppRuntime::new(
                dir.path().join("data"),
                engines_dir,
                Arc::new(ReadyGpu),
                Arc::new(StubUv),
                MediaTools::default(),
                None,
            )
            .unwrap()
            .with_engine_command_overrides(overrides),
        );

        let (tx1, mut rx1) = mpsc::unbounded_channel();
        let submitted = runtime
            .submit_job(
                SubmitJobInput {
                    checkpoint_mode: Default::default(),
                    source_path: source,
                    output_directory: output_dir,
                    clip_range: None,
                    stages: vec![
                        VideoStageInput::WatermarkRemoval {
                            keep_zones: Default::default(),
                            auto_detect: Default::default(),
                            neighbor_length: Default::default(),
                            ref_stride: Default::default(),
                            subvideo_length: Default::default(),
                            raft_iter: Default::default(),
                            mask_dilation: Default::default(),
                            fp16: Default::default(),
                            engine_id: WATERMARK_LAMA_ENGINE_ID.into(),
                            mask_regions: vec![[0.5, 0.5, 0.3, 0.2]],
                            crop_padding: Some(16),
                            chunk_frames: None,
                            max_img_size: None,
                            num_inference_steps: None,
                            model_path: None,
                            dry_run_inpaint: true,
                        },
                        VideoStageInput::MosaicRestoration {
                            engine_id: MOSAIC_KUKKIRI_KIYO_V4_ENGINE_ID.into(),
                            model: Some("kiyo-v4".into()),
                            sensitivity: Some("high".into()),
                            staged_mode: None,
                            staged_passes: None,
                            min_free_vram_mb: None,
                            skip_check: false,
                            dry_run_restore: true,
                        },
                    ],
                    hardware_tier: Some(HardwareTier::Gb16),
                    mask_regions: Vec::new(),
                    crop_padding: 64,
                    codec: NvencCodec::Hevc,
                    private_mode: false,
                    dry_run_inpaint: false,
                    subtitle: None,
                },
                move |event| {
                    let _ = tx1.send(event);
                },
            )
            .unwrap();

        while let Some(event) = tokio::time::timeout(Duration::from_secs(60), rx1.recv())
            .await
            .expect("timed out waiting for initial failure")
        {
            if event.state != "running" {
                assert_eq!(event.state, "failed");
                break;
            }
        }

        fs::remove_file(&stage2_flag).unwrap();

        // Race two OS threads calling AppRuntime::resume_job simultaneously at a Barrier.
        let barrier = Arc::new(std::sync::Barrier::new(2));
        let rt_handle = tokio::runtime::Handle::current();
        let mut threads = Vec::new();
        for _ in 0..2 {
            let rt = runtime.clone();
            let job_id = submitted.id.clone();
            let b = barrier.clone();
            let handle = rt_handle.clone();
            threads.push(std::thread::spawn(move || {
                let _guard = handle.enter();
                let (tx, rx) = mpsc::unbounded_channel();
                b.wait();
                let res = rt.resume_job(&job_id, move |event| {
                    let _ = tx.send(event);
                });
                (res, rx)
            }));
        }

        let (res_a, rx_a) = threads.pop().unwrap().join().unwrap();
        let (res_b, rx_b) = threads.pop().unwrap().join().unwrap();
        let (winner_summary, mut winner_rx, loser_err) = match (res_a, res_b) {
            (Ok(summary), Err(err)) => (summary, rx_a, err),
            (Err(err), Ok(summary)) => (summary, rx_b, err),
            (Ok(_), Ok(_)) => panic!("both concurrent resume_job calls succeeded"),
            (Err(e1), Err(e2)) => panic!("both concurrent resume_job calls failed: {e1}; {e2}"),
        };
        assert_eq!(winner_summary.state, "running");
        assert_eq!(winner_summary.run_generation, 2);
        assert!(
            loser_err.contains("already running") || loser_err.contains("already active"),
            "unexpected loser error: {loser_err}"
        );

        // Wait for at least one running progress event, verify state was not corrupted, then cancel.
        let mut cancelled = false;
        let mut terminal = None;
        while let Some(event) = tokio::time::timeout(Duration::from_secs(60), winner_rx.recv())
            .await
            .expect("timed out waiting for winner events")
        {
            if !cancelled && event.state == "running" && event.completed > 0 {
                assert!(runtime.power_blocked(false, &[]).unwrap());
                let listed = runtime.list_jobs().unwrap();
                let current = listed.iter().find(|j| j.id == submitted.id).unwrap();
                assert_eq!(
                    current.state, "running",
                    "losing resume corrupted winning job state"
                );
                assert!(
                    runtime.cancel_job(&submitted.id).unwrap(),
                    "cancel_job must return Ok(true) on active resumed job"
                );
                cancelled = true;
            }
            if event.state != "running" {
                terminal = Some(event);
                break;
            }
        }
        assert!(cancelled, "job finished before cancel could be exercised");
        assert_eq!(terminal.unwrap().state, "cancelled");
    }

    #[tokio::test]
    async fn minor_1_hardware_tier_presets_apply_when_stage_params_omitted() {
        if !lama_deps_available() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("short.mp4");
        let output_dir = dir.path().join("outputs");
        fs::create_dir(&output_dir).unwrap();
        make_test_video(&source, 1);

        let engines_dir = test_engines_dir();
        let params_log = dir.path().join("tspan_received_params.json");
        let spy_wrapper = dir.path().join("tspan_spy.py");
        fs::write(
            &spy_wrapper,
            format!(
                r#"
import importlib.util, json, sys
from pathlib import Path
sys.path.insert(0, {sdk:?})
import hinomo_ipc
session = hinomo_ipc.EngineSession()
spec = session.receive_run()
session.emit("ready")
Path({log:?}).write_text(json.dumps(spec["params"]), encoding="utf-8")
loader = importlib.util.spec_from_file_location("tspan_entry", {target:?})
mod = importlib.util.module_from_spec(loader)
loader.loader.exec_module(mod)
raise SystemExit(mod.run(session, mod.parse_request(spec)))
"#,
                sdk = engines_dir.join("sdk").to_string_lossy(),
                log = params_log.to_string_lossy(),
                target = engines_dir
                    .join("upscale-tspan")
                    .join("entrypoint.py")
                    .to_string_lossy(),
            ),
        )
        .unwrap();

        let mut overrides = all_engine_overrides(&engines_dir);
        overrides.insert(
            UPSCALE_TSPAN_ENGINE_ID.into(),
            EngineCommand {
                program: python_for_tests(),
                args: vec![spy_wrapper.into_os_string()],
            },
        );

        let runtime = AppRuntime::new(
            dir.path().join("data"),
            engines_dir,
            Arc::new(ReadyGpu),
            Arc::new(StubUv),
            MediaTools::default(),
            None,
        )
        .unwrap()
        .with_engine_command_overrides(overrides);

        let (tx, mut rx) = mpsc::unbounded_channel();
        runtime
            .submit_job(
                SubmitJobInput {
                    checkpoint_mode: Default::default(),
                    source_path: source,
                    output_directory: output_dir,
                    clip_range: None,
                    stages: vec![VideoStageInput::Upscaling {
                        mode: Default::default(),
                        sparse_ratio: Default::default(),
                        local_range: Default::default(),
                        color_fix: Default::default(),
                        engine_id: UPSCALE_TSPAN_ENGINE_ID.into(),
                        scale: None,
                        tile_size: None,
                        tile_overlap: None,
                        precision: None,
                        attention: None,
                        color_correction: None,
                        vae_encode_tile_size: None,
                        vae_decode_tile_size: None,
                        vae_overlap: None,
                        batch_size: None,
                        blocks_to_swap: None,
                        model_path: None,
                        dry_run_upscale: true,
                    }],
                    hardware_tier: Some(HardwareTier::Gb8),
                    mask_regions: Vec::new(),
                    crop_padding: 64,
                    codec: NvencCodec::Hevc,
                    private_mode: false,
                    dry_run_inpaint: false,
                    subtitle: None,
                },
                move |event| {
                    let _ = tx.send(event);
                },
            )
            .unwrap();

        let mut terminal = None;
        while let Some(event) = tokio::time::timeout(Duration::from_secs(60), rx.recv())
            .await
            .expect("timed out waiting for tier preset job")
        {
            if event.state != "running" {
                terminal = Some(event);
                break;
            }
        }
        assert_eq!(terminal.unwrap().state, "completed");

        let received: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&params_log).unwrap()).unwrap();
        assert_eq!(
            received["tile_size"], 256,
            "Gb8 HardwareTier preset must set tile_size=256 when omitted: {received}"
        );
        assert_eq!(received["scale"], 2);
        assert_eq!(received["tile_overlap"], 32);
    }

    #[tokio::test]
    async fn minor_2_restart_resume_preserves_original_nvenc_codec() {
        if !lama_deps_available() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        let source = dir.path().join("short.mp4");
        let output_dir = dir.path().join("outputs");
        fs::create_dir(&output_dir).unwrap();
        make_test_video(&source, 1);

        let engines_dir = test_engines_dir();
        let stage2_flag = dir.path().join("fail_stage2.flag");
        fs::write(&stage2_flag, b"fail").unwrap();
        let stage2_wrapper = dir.path().join("stage2_codec_wrapper.py");
        fs::write(
            &stage2_wrapper,
            format!(
                r#"
import runpy, sys
from pathlib import Path
if Path({flag:?}).exists():
    sys.path.insert(0, {sdk:?})
    import hinomo_ipc
    session = hinomo_ipc.EngineSession()
    session.receive_run()
    session.emit("ready")
    session.error("ENGINE_CRASH", "injected stage 2 failure")
    raise SystemExit(1)
runpy.run_path({target:?}, run_name="__main__")
"#,
                flag = stage2_flag.to_string_lossy(),
                sdk = engines_dir.join("sdk").to_string_lossy(),
                target = engines_dir
                    .join("mosaic-kukkiri-kiyo-v4")
                    .join("entrypoint.py")
                    .to_string_lossy(),
            ),
        )
        .unwrap();

        let make_overrides = || {
            let mut overrides = all_engine_overrides(&engines_dir);
            overrides.insert(
                MOSAIC_KUKKIRI_KIYO_V4_ENGINE_ID.into(),
                EngineCommand {
                    program: python_for_tests(),
                    args: vec![stage2_wrapper.clone().into_os_string()],
                },
            );
            overrides
        };

        // Run 1: submit with NvencCodec::H264, fail at Stage 2, then drop AppRuntime (simulate restart).
        let job_id = {
            let runtime = AppRuntime::new(
                data_dir.clone(),
                engines_dir.clone(),
                Arc::new(ReadyGpu),
                Arc::new(StubUv),
                MediaTools::default(),
                None,
            )
            .unwrap()
            .with_engine_command_overrides(make_overrides());

            let (tx, mut rx) = mpsc::unbounded_channel();
            let submitted = runtime
                .submit_job(
                    SubmitJobInput {
                        checkpoint_mode: Default::default(),
                        source_path: source,
                        output_directory: output_dir,
                        clip_range: None,
                        stages: vec![
                            VideoStageInput::WatermarkRemoval {
                                keep_zones: Default::default(),
                                auto_detect: Default::default(),
                                neighbor_length: Default::default(),
                                ref_stride: Default::default(),
                                subvideo_length: Default::default(),
                                raft_iter: Default::default(),
                                mask_dilation: Default::default(),
                                fp16: Default::default(),
                                engine_id: WATERMARK_LAMA_ENGINE_ID.into(),
                                mask_regions: vec![[0.5, 0.5, 0.3, 0.2]],
                                crop_padding: Some(16),
                                chunk_frames: None,
                                max_img_size: None,
                                num_inference_steps: None,
                                model_path: None,
                                dry_run_inpaint: true,
                            },
                            VideoStageInput::MosaicRestoration {
                                engine_id: MOSAIC_KUKKIRI_KIYO_V4_ENGINE_ID.into(),
                                model: None,
                                sensitivity: None,
                                staged_mode: None,
                                staged_passes: None,
                                min_free_vram_mb: None,
                                skip_check: false,
                                dry_run_restore: true,
                            },
                        ],
                        hardware_tier: Some(HardwareTier::Gb16),
                        mask_regions: Vec::new(),
                        crop_padding: 64,
                        codec: NvencCodec::H264,
                        private_mode: false,
                        dry_run_inpaint: false,
                        subtitle: None,
                    },
                    move |event| {
                        let _ = tx.send(event);
                    },
                )
                .unwrap();
            while let Some(event) = tokio::time::timeout(Duration::from_secs(60), rx.recv())
                .await
                .expect("timed out waiting for stage 2 failure")
            {
                if event.state != "running" {
                    assert_eq!(event.state, "failed");
                    break;
                }
            }
            submitted.id
        };

        // Run 2: brand new AppRuntime after simulated restart -> resume_job must preserve H264 codec.
        fs::remove_file(&stage2_flag).unwrap();
        let restarted = AppRuntime::new(
            data_dir,
            engines_dir.clone(),
            Arc::new(ReadyGpu),
            Arc::new(StubUv),
            MediaTools::default(),
            None,
        )
        .unwrap()
        .with_engine_command_overrides(make_overrides());

        let listed_before = restarted.list_jobs().unwrap();
        let stored_entry = listed_before.iter().find(|j| j.id == job_id).unwrap();
        assert_eq!(stored_entry.codec, Some(NvencCodec::H264));
        assert!(stored_entry.resumable);

        let (tx, mut rx) = mpsc::unbounded_channel();
        let resumed = restarted
            .resume_job(&job_id, move |event| {
                let _ = tx.send(event);
            })
            .unwrap();
        assert_eq!(resumed.codec, Some(NvencCodec::H264));

        let mut terminal = None;
        while let Some(event) = tokio::time::timeout(Duration::from_secs(60), rx.recv())
            .await
            .expect("timed out waiting for restarted resume completion")
        {
            if event.state != "running" {
                terminal = Some(event);
                break;
            }
        }
        let terminal = terminal.unwrap();
        assert_eq!(terminal.state, "completed");
        let info = MediaTools::default()
            .probe(&terminal.outputs[0].path)
            .unwrap();
        assert_eq!(
            info.video_codec, "h264",
            "resumed job after restart must preserve original H264 codec"
        );
    }

    #[tokio::test]
    async fn minor_4_list_jobs_preserves_deterministic_newest_first_order() {
        if !lama_deps_available() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        let source = dir.path().join("short.mp4");
        let output_dir = dir.path().join("outputs");
        fs::create_dir(&output_dir).unwrap();
        make_test_video(&source, 1);

        let engines_dir = test_engines_dir();
        let mut submitted_ids = Vec::new();
        {
            let runtime = AppRuntime::new(
                data_dir.clone(),
                engines_dir.clone(),
                Arc::new(ReadyGpu),
                Arc::new(StubUv),
                MediaTools::default(),
                None,
            )
            .unwrap()
            .with_engine_command_overrides(all_engine_overrides(&engines_dir));

            for _ in 0..3 {
                let (tx, mut rx) = mpsc::unbounded_channel();
                let summary = runtime
                    .submit_job(
                        SubmitJobInput {
                            checkpoint_mode: Default::default(),
                            source_path: source.clone(),
                            output_directory: output_dir.clone(),
                            clip_range: None,
                            stages: vec![VideoStageInput::MosaicRestoration {
                                engine_id: MOSAIC_KUKKIRI_KIYO_V4_ENGINE_ID.into(),
                                model: None,
                                sensitivity: None,
                                staged_mode: None,
                                staged_passes: None,
                                min_free_vram_mb: None,
                                skip_check: false,
                                dry_run_restore: true,
                            }],
                            hardware_tier: Some(HardwareTier::Gb16),
                            mask_regions: Vec::new(),
                            crop_padding: 64,
                            codec: NvencCodec::Hevc,
                            private_mode: false,
                            dry_run_inpaint: false,
                            subtitle: None,
                        },
                        move |event| {
                            let _ = tx.send(event);
                        },
                    )
                    .unwrap();
                submitted_ids.push(summary.id);
                while let Some(event) = tokio::time::timeout(Duration::from_secs(60), rx.recv())
                    .await
                    .expect("timed out")
                {
                    if event.state != "running" {
                        assert_eq!(event.state, "completed");
                        break;
                    }
                }
            }

            let in_memory_ids: Vec<String> = runtime
                .list_jobs()
                .unwrap()
                .into_iter()
                .map(|j| j.id)
                .collect();
            let expected: Vec<String> = submitted_ids.iter().rev().cloned().collect();
            assert_eq!(in_memory_ids, expected);
        }

        // After restart, SQLite ORDER BY rowid DESC order must also remain deterministic newest-first.
        let restarted = AppRuntime::new(
            data_dir,
            engines_dir,
            Arc::new(ReadyGpu),
            Arc::new(StubUv),
            MediaTools::default(),
            None,
        )
        .unwrap();
        let expected: Vec<String> = submitted_ids.iter().rev().cloned().collect();
        for _ in 0..5 {
            let persisted_ids: Vec<String> = restarted
                .list_jobs()
                .unwrap()
                .into_iter()
                .map(|j| j.id)
                .collect();
            assert_eq!(persisted_ids, expected);
        }
    }

    struct StubM3bTransport {
        remote_calls: std::sync::atomic::AtomicUsize,
        local_calls: std::sync::atomic::AtomicUsize,
        saw_dict: std::sync::atomic::AtomicBool,
        refuse_first_and_fail_local_second: bool,
    }

    #[async_trait]
    impl TranslationTransport for StubM3bTransport {
        async fn complete(
            &self,
            request: TranslationRequest<'_>,
        ) -> Result<TranslationResponse, TranslateError> {
            if request
                .dictionary
                .instruction()
                .contains("\"星の名前\" => \"별의 이름\"")
            {
                self.saw_dict
                    .store(true, std::sync::atomic::Ordering::SeqCst);
            }
            match request.endpoint.location() {
                TranslationLocation::Remote => {
                    self.remote_calls
                        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    if self.refuse_first_and_fail_local_second && request.chunk.start_index == 0 {
                        return Ok(TranslationResponse {
                            text: None,
                            explicit_refusal: true,
                        });
                    }
                    if self.refuse_first_and_fail_local_second && request.chunk.start_index > 0 {
                        return Err(TranslateError::Transport);
                    }
                    let lines: Vec<String> = request
                        .chunk
                        .lines
                        .iter()
                        .enumerate()
                        .map(|(i, _)| format!("원격 {}", request.chunk.start_index + i))
                        .collect();
                    Ok(TranslationResponse {
                        text: Some(lines.join("\n")),
                        explicit_refusal: false,
                    })
                }
                TranslationLocation::Local => {
                    self.local_calls
                        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    if self.refuse_first_and_fail_local_second && request.chunk.start_index > 0 {
                        return Err(TranslateError::Transport);
                    }
                    let lines: Vec<String> = request
                        .chunk
                        .lines
                        .iter()
                        .enumerate()
                        .map(|(i, _)| format!("로컬폴백 {}", request.chunk.start_index + i))
                        .collect();
                    Ok(TranslationResponse {
                        text: Some(lines.join("\n")),
                        explicit_refusal: false,
                    })
                }
            }
        }
    }

    fn make_m3b_av_source(path: &Path, seconds: u32) {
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

    #[test]
    fn m3b_translation_profile_and_keyring_secret_isolation_crud() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        let secrets = Arc::new(MemorySecretStore::default());
        let transport = Arc::new(DisabledTranslationTransport);
        let runtime = AppRuntime::new_with_services(
            data_dir.clone(),
            test_engines_dir(),
            Arc::new(ReadyGpu),
            Arc::new(StubUv),
            MediaTools::default(),
            None,
            secrets.clone(),
            transport,
        )
        .unwrap();

        let plaintext_key = "sk-hinomo-secret-key-must-never-touch-sqlite";
        let saved = runtime
            .save_translation_profile(SaveTranslationProfileInput {
                id: Some("deepseek-main".into()),
                name: "DeepSeek Main".into(),
                base_url: "https://api.deepseek.com/v1/chat/completions".into(),
                model: "deepseek-chat".into(),
                is_local: false,
                api_key: Some(plaintext_key.into()),
                clear_api_key: false,
            })
            .unwrap();
        assert_eq!(saved.id, "deepseek-main");
        assert!(saved.has_credential);

        // SecretStore holds the credential while SQLite raw bytes contain zero plaintext secret.
        let stored_profile = runtime
            .sqlite
            .load_translation_profile("deepseek-main")
            .unwrap()
            .unwrap();
        let cid = stored_profile
            .credential_id
            .clone()
            .expect("credential_id set");
        assert_eq!(secrets.get(&cid).unwrap().as_deref(), Some(plaintext_key));
        let db_bytes = fs::read(data_dir.join("hinomo.sqlite")).unwrap();
        assert!(
            !db_bytes
                .windows(plaintext_key.len())
                .any(|w| w == plaintext_key.as_bytes()),
            "plaintext API key leaked into SQLite"
        );

        // Update without api_key preserves existing Keyring entry.
        let updated = runtime
            .save_translation_profile(SaveTranslationProfileInput {
                id: Some("deepseek-main".into()),
                name: "DeepSeek Updated".into(),
                base_url: "https://api.deepseek.com/v1/chat/completions".into(),
                model: "deepseek-reasoner".into(),
                is_local: false,
                api_key: None,
                clear_api_key: false,
            })
            .unwrap();
        assert!(updated.has_credential);
        assert_eq!(updated.name, "DeepSeek Updated");
        assert_eq!(secrets.get(&cid).unwrap().as_deref(), Some(plaintext_key));

        // Reject spoofed local flag and insecure HTTP remote.
        assert!(runtime
            .save_translation_profile(SaveTranslationProfileInput {
                id: None,
                name: "Bad".into(),
                base_url: "http://api.deepseek.com/v1/chat/completions".into(),
                model: "deepseek-chat".into(),
                is_local: false,
                api_key: None,
                clear_api_key: false,
            })
            .is_err());

        // Clear API key deletes secret from Keyring.
        let cleared = runtime
            .save_translation_profile(SaveTranslationProfileInput {
                id: Some("deepseek-main".into()),
                name: "DeepSeek Updated".into(),
                base_url: "https://api.deepseek.com/v1/chat/completions".into(),
                model: "deepseek-reasoner".into(),
                is_local: false,
                api_key: None,
                clear_api_key: true,
            })
            .unwrap();
        assert!(!cleared.has_credential);
        assert_eq!(secrets.get(&cid).unwrap(), None);

        // Re-save with key then delete profile: Keyring secret must be removed too.
        runtime
            .save_translation_profile(SaveTranslationProfileInput {
                id: Some("deepseek-main".into()),
                name: "DeepSeek Updated".into(),
                base_url: "https://api.deepseek.com/v1/chat/completions".into(),
                model: "deepseek-reasoner".into(),
                is_local: false,
                api_key: Some(plaintext_key.into()),
                clear_api_key: false,
            })
            .unwrap();
        let new_cid = runtime
            .sqlite
            .load_translation_profile("deepseek-main")
            .unwrap()
            .unwrap()
            .credential_id
            .unwrap();
        assert!(runtime.delete_translation_profile("deepseek-main").unwrap());
        assert!(runtime.list_translation_profiles().unwrap().is_empty());
        assert_eq!(secrets.get(&new_cid).unwrap(), None);
    }

    #[test]
    fn m3b_term_dictionary_crud() {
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

        let saved = runtime
            .save_term_dictionary(SaveTermDictionaryInput {
                name: "anime-terms".into(),
                entries: vec![TermEntry {
                    source: "星の名前".into(),
                    target: "별의 이름".into(),
                }],
            })
            .unwrap();
        assert_eq!(saved.name, "anime-terms");
        assert_eq!(runtime.list_term_dictionaries().unwrap().len(), 1);
        assert!(runtime
            .save_term_dictionary(SaveTermDictionaryInput {
                name: " ".into(),
                entries: Vec::new(),
            })
            .is_err());
        assert!(runtime.delete_term_dictionary("anime-terms").unwrap());
        assert!(runtime.list_term_dictionaries().unwrap().is_empty());
    }

    #[tokio::test]
    async fn m3b_submit_job_video_stt_dual_translation_soft_mux_and_untranslated_warning() {
        let py = env::var_os("HINOMO_PYTHON")
            .map(PathBuf::from)
            .unwrap_or_else(|| "python".into());
        let py_ok = std::process::Command::new(&py)
            .args(["-c", "import av, cv2, numpy"])
            .output()
            .is_ok_and(|o| o.status.success());
        let ff_ok = std::process::Command::new("ffmpeg")
            .arg("-version")
            .output()
            .is_ok_and(|o| o.status.success());
        assert!(
            py_ok && ff_ok,
            "requires ffmpeg and HINOMO_PYTHON with av, cv2, numpy"
        );

        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("clip_m3b.mp4");
        let output_dir = dir.path().join("outputs");
        fs::create_dir(&output_dir).unwrap();
        make_m3b_av_source(&source, 6);

        let engines_dir = test_engines_dir();
        let mut overrides = HashMap::new();
        overrides.insert(
            WATERMARK_LAMA_ENGINE_ID.to_owned(),
            EngineCommand {
                program: py.clone(),
                args: vec![engines_dir
                    .join("watermark-lama/entrypoint.py")
                    .into_os_string()],
            },
        );
        overrides.insert(
            STT_KOTOBA_WHISPER_ENGINE_ID.to_owned(),
            EngineCommand {
                program: py,
                args: vec![engines_dir
                    .join("stt-kotoba-whisper/entrypoint.py")
                    .into_os_string()],
            },
        );

        let secrets = Arc::new(MemorySecretStore::default());
        let transport = Arc::new(StubM3bTransport {
            remote_calls: std::sync::atomic::AtomicUsize::new(0),
            local_calls: std::sync::atomic::AtomicUsize::new(0),
            saw_dict: std::sync::atomic::AtomicBool::new(false),
            refuse_first_and_fail_local_second: true,
        });
        let runtime = AppRuntime::new_with_services(
            dir.path().join("data"),
            engines_dir,
            Arc::new(ReadyGpu),
            Arc::new(StubUv),
            MediaTools::default(),
            None,
            secrets,
            transport.clone(),
        )
        .unwrap()
        .with_engine_command_overrides(overrides);

        runtime
            .save_translation_profile(SaveTranslationProfileInput {
                id: Some("remote-ds".into()),
                name: "DeepSeek".into(),
                base_url: "https://api.deepseek.example/v1/chat/completions".into(),
                model: "deepseek-chat".into(),
                is_local: false,
                api_key: Some("sk-test-m3b".into()),
                clear_api_key: false,
            })
            .unwrap();
        runtime
            .save_translation_profile(SaveTranslationProfileInput {
                id: Some("local-basalt".into()),
                name: "Basalt Local".into(),
                base_url: "http://127.0.0.1:11434/v1/chat/completions".into(),
                model: "basalt-local".into(),
                is_local: true,
                api_key: None,
                clear_api_key: false,
            })
            .unwrap();
        runtime
            .save_term_dictionary(SaveTermDictionaryInput {
                name: "show".into(),
                entries: vec![TermEntry {
                    source: "星の名前".into(),
                    target: "별의 이름".into(),
                }],
            })
            .unwrap();

        let (tx, mut rx) = mpsc::unbounded_channel();
        let submitted = runtime
            .submit_job(
                SubmitJobInput {
                    checkpoint_mode: Default::default(),
                    source_path: source,
                    output_directory: output_dir.clone(),
                    clip_range: Some(ClipRangeInput {
                        start_ms: 0,
                        end_ms: 5200,
                    }),
                    stages: vec![VideoStageInput::WatermarkRemoval {
                        keep_zones: Default::default(),
                        auto_detect: Default::default(),
                        neighbor_length: Default::default(),
                        ref_stride: Default::default(),
                        subvideo_length: Default::default(),
                        raft_iter: Default::default(),
                        mask_dilation: Default::default(),
                        fp16: Default::default(),
                        engine_id: WATERMARK_LAMA_ENGINE_ID.into(),
                        mask_regions: vec![[0.5, 0.5, 0.3, 0.2]],
                        crop_padding: Some(16),
                        chunk_frames: None,
                        max_img_size: None,
                        num_inference_steps: None,
                        model_path: None,
                        dry_run_inpaint: true,
                    }],
                    hardware_tier: None,
                    mask_regions: vec![[0.5, 0.5, 0.3, 0.2]],
                    crop_padding: 16,
                    codec: NvencCodec::Hevc,
                    private_mode: false,
                    dry_run_inpaint: true,
                    subtitle: Some(SubtitleJobInput {
                        stt_engine_id: STT_KOTOBA_WHISPER_ENGINE_ID.into(),
                        source_language: "ja".into(),
                        target_language: "ko".into(),
                        dry_run_stt: true,
                        remote_profile_id: Some("remote-ds".into()),
                        local_profile_id: Some("local-basalt".into()),
                        local_only: false,
                        local_required_vram_mb: 2048,
                        dictionary_name: Some("show".into()),
                        write_srt: true,
                        dual_subtitles: true,
                        soft_mux: true,
                        approve_private_remote: false,
                        approved_private_remote_origin: None,
                        private_remote_approval_id: None,
                        chunk_lines: Some(2),
                    }),
                },
                move |event| {
                    let _ = tx.send(event);
                },
            )
            .unwrap();

        let mut terminal = None;
        while let Some(event) = tokio::time::timeout(Duration::from_secs(60), rx.recv())
            .await
            .unwrap()
        {
            if event.state != "running" {
                terminal = Some(event);
                break;
            }
        }
        let terminal = terminal.expect("missing terminal event");
        assert_eq!(terminal.state, "completed", "{:?}", terminal.failure);
        assert!(terminal.untranslated_count > 0);
        assert!(transport.saw_dict.load(std::sync::atomic::Ordering::SeqCst));
        assert!(output_dir.join("clip_m3b.ko.srt").is_file());
        assert!(output_dir.join("clip_m3b.dual.srt").is_file());

        let video_out = terminal
            .outputs
            .iter()
            .find(|a| a.kind == hinomo_core::domain::OutputArtifactKind::Video)
            .unwrap();
        let probe = MediaTools::default().probe(&video_out.path).unwrap();
        assert_eq!(probe.subtitle_codecs, vec!["mov_text"]);

        let summary = runtime
            .list_jobs()
            .unwrap()
            .into_iter()
            .find(|j| j.id == submitted.id)
            .unwrap();
        assert_eq!(summary.untranslated_count, terminal.untranslated_count);
    }

    #[tokio::test]
    async fn m3b_submit_job_private_mode_blocks_remote_without_approval() {
        let py = env::var_os("HINOMO_PYTHON")
            .map(PathBuf::from)
            .unwrap_or_else(|| "python".into());
        let py_ok = std::process::Command::new(&py)
            .args(["-c", "import av, numpy"])
            .output()
            .is_ok_and(|o| o.status.success());
        let ff_ok = std::process::Command::new("ffmpeg")
            .arg("-version")
            .output()
            .is_ok_and(|o| o.status.success());
        assert!(
            py_ok && ff_ok,
            "requires ffmpeg and HINOMO_PYTHON with av, numpy"
        );

        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("priv_sub.mp4");
        let output_dir = dir.path().join("outputs");
        fs::create_dir(&output_dir).unwrap();
        make_m3b_av_source(&source, 3);

        let engines_dir = test_engines_dir();
        let mut overrides = HashMap::new();
        overrides.insert(
            STT_KOTOBA_WHISPER_ENGINE_ID.to_owned(),
            EngineCommand {
                program: py,
                args: vec![engines_dir
                    .join("stt-kotoba-whisper/entrypoint.py")
                    .into_os_string()],
            },
        );

        let transport = Arc::new(StubM3bTransport {
            remote_calls: std::sync::atomic::AtomicUsize::new(0),
            local_calls: std::sync::atomic::AtomicUsize::new(0),
            saw_dict: std::sync::atomic::AtomicBool::new(false),
            refuse_first_and_fail_local_second: false,
        });
        let runtime = AppRuntime::new_with_services(
            dir.path().join("data"),
            engines_dir,
            Arc::new(ReadyGpu),
            Arc::new(StubUv),
            MediaTools::default(),
            None,
            Arc::new(MemorySecretStore::default()),
            transport.clone(),
        )
        .unwrap()
        .with_engine_command_overrides(overrides);

        runtime
            .save_translation_profile(SaveTranslationProfileInput {
                id: Some("remote-ds".into()),
                name: "DeepSeek".into(),
                base_url: "https://api.deepseek.example/v1/chat/completions".into(),
                model: "deepseek-chat".into(),
                is_local: false,
                api_key: None,
                clear_api_key: false,
            })
            .unwrap();

        let (tx, mut rx) = mpsc::unbounded_channel();
        runtime
            .submit_job(
                SubmitJobInput {
                    checkpoint_mode: Default::default(),
                    source_path: source,
                    output_directory: output_dir,
                    clip_range: None,
                    stages: Vec::new(),
                    hardware_tier: None,
                    mask_regions: Vec::new(),
                    crop_padding: 64,
                    codec: NvencCodec::Hevc,
                    private_mode: true,
                    dry_run_inpaint: false,
                    subtitle: Some(SubtitleJobInput {
                        stt_engine_id: STT_KOTOBA_WHISPER_ENGINE_ID.into(),
                        source_language: "ja".into(),
                        target_language: "ko".into(),
                        dry_run_stt: true,
                        remote_profile_id: Some("remote-ds".into()),
                        local_profile_id: None,
                        local_only: false,
                        local_required_vram_mb: 0,
                        dictionary_name: None,
                        write_srt: false,
                        dual_subtitles: false,
                        soft_mux: false,
                        approve_private_remote: false,
                        approved_private_remote_origin: None,
                        private_remote_approval_id: None,
                        chunk_lines: None,
                    }),
                },
                move |event| {
                    let _ = tx.send(event);
                },
            )
            .unwrap();

        let mut terminal = None;
        while let Some(event) = tokio::time::timeout(Duration::from_secs(60), rx.recv())
            .await
            .unwrap()
        {
            if event.state != "running" {
                terminal = Some(event);
                break;
            }
        }
        let terminal = terminal.expect("missing terminal event");
        assert_eq!(terminal.state, "completed", "{:?}", terminal.failure);
        assert_eq!(
            transport
                .remote_calls
                .load(std::sync::atomic::Ordering::SeqCst),
            0
        );
        assert!(terminal.untranslated_count > 0);
        assert_eq!(runtime.sqlite_job_count().unwrap(), 0);
    }

    struct ToggleFailDeleteSecretStore {
        inner: MemorySecretStore,
        fail_delete: std::sync::atomic::AtomicBool,
    }

    impl SecretStore for ToggleFailDeleteSecretStore {
        fn set(&self, id: &str, value: &str) -> Result<(), hinomo_runtime::keyring::SecretError> {
            self.inner.set(id, value)
        }
        fn get(&self, id: &str) -> Result<Option<String>, hinomo_runtime::keyring::SecretError> {
            self.inner.get(id)
        }
        fn delete(&self, id: &str) -> Result<(), hinomo_runtime::keyring::SecretError> {
            if self.fail_delete.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(hinomo_runtime::keyring::SecretError);
            }
            self.inner.delete(id)
        }
    }

    #[test]
    fn m3b_major2_and_minor1_cow_keyring_swap_rollback_and_origin_guard() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        let secrets = Arc::new(ToggleFailDeleteSecretStore {
            inner: MemorySecretStore::default(),
            fail_delete: std::sync::atomic::AtomicBool::new(false),
        });
        let runtime = AppRuntime::new_with_services(
            data_dir.clone(),
            test_engines_dir(),
            Arc::new(ReadyGpu),
            Arc::new(StubUv),
            MediaTools::default(),
            None,
            secrets.clone(),
            Arc::new(DisabledTranslationTransport),
        )
        .unwrap();

        let key_v1 = "sk-v1-original-secret";
        let key_v2 = "sk-v2-rotated-secret";

        runtime
            .save_translation_profile(SaveTranslationProfileInput {
                id: Some("ds".into()),
                name: "DeepSeek".into(),
                base_url: "https://api.deepseek.com/v1/chat/completions".into(),
                model: "deepseek-chat".into(),
                is_local: false,
                api_key: Some(key_v1.into()),
                clear_api_key: false,
            })
            .unwrap();
        let cid_v1 = runtime
            .sqlite
            .load_translation_profile("ds")
            .unwrap()
            .unwrap()
            .credential_id
            .unwrap();
        assert_eq!(secrets.get(&cid_v1).unwrap().as_deref(), Some(key_v1));

        // MINOR-1: changing origin without supplying a new API key or clear_api_key must fail.
        assert!(runtime
            .save_translation_profile(SaveTranslationProfileInput {
                id: Some("ds".into()),
                name: "DeepSeek Moved".into(),
                base_url: "https://evil.example.com/v1/chat/completions".into(),
                model: "deepseek-chat".into(),
                is_local: false,
                api_key: None,
                clear_api_key: false,
            })
            .is_err());
        // MINOR-1: changing is_local without supplying a new key or clear_api_key must fail.
        assert!(runtime
            .save_translation_profile(SaveTranslationProfileInput {
                id: Some("ds".into()),
                name: "DeepSeek Local".into(),
                base_url: "http://127.0.0.1:11434/v1/chat/completions".into(),
                model: "qwen".into(),
                is_local: true,
                api_key: None,
                clear_api_key: false,
            })
            .is_err());
        assert_eq!(secrets.get(&cid_v1).unwrap().as_deref(), Some(key_v1));

        // (a) Rotating API key allocates a NEW UUID and deletes the old UUID after SQLite commit.
        runtime
            .save_translation_profile(SaveTranslationProfileInput {
                id: Some("ds".into()),
                name: "DeepSeek".into(),
                base_url: "https://api.deepseek.com/v1/chat/completions".into(),
                model: "deepseek-chat".into(),
                is_local: false,
                api_key: Some(key_v2.into()),
                clear_api_key: false,
            })
            .unwrap();
        let cid_v2 = runtime
            .sqlite
            .load_translation_profile("ds")
            .unwrap()
            .unwrap()
            .credential_id
            .unwrap();
        assert_ne!(cid_v1, cid_v2);
        assert_eq!(secrets.get(&cid_v1).unwrap(), None);
        assert_eq!(secrets.get(&cid_v2).unwrap().as_deref(), Some(key_v2));

        // (b) Inject SQLite write failure via trigger: both key rotation and clear_api_key must preserve cid_v2 / key_v2.
        let conn = rusqlite::Connection::open(data_dir.join("hinomo.sqlite")).unwrap();
        conn.execute_batch(
            "CREATE TRIGGER fail_profile_insert BEFORE INSERT ON translation_profiles BEGIN SELECT RAISE(ABORT, 'injected sqlite error'); END;",
        )
        .unwrap();

        assert!(runtime
            .save_translation_profile(SaveTranslationProfileInput {
                id: Some("ds".into()),
                name: "DeepSeek".into(),
                base_url: "https://api.deepseek.com/v1/chat/completions".into(),
                model: "deepseek-chat".into(),
                is_local: false,
                api_key: Some("sk-v3-aborted".into()),
                clear_api_key: false,
            })
            .is_err());
        assert_eq!(
            runtime
                .sqlite
                .load_translation_profile("ds")
                .unwrap()
                .unwrap()
                .credential_id
                .as_deref(),
            Some(cid_v2.as_str())
        );
        assert_eq!(secrets.get(&cid_v2).unwrap().as_deref(), Some(key_v2));

        assert!(runtime
            .save_translation_profile(SaveTranslationProfileInput {
                id: Some("ds".into()),
                name: "DeepSeek".into(),
                base_url: "https://api.deepseek.com/v1/chat/completions".into(),
                model: "deepseek-chat".into(),
                is_local: false,
                api_key: None,
                clear_api_key: true,
            })
            .is_err());
        assert_eq!(
            runtime
                .sqlite
                .load_translation_profile("ds")
                .unwrap()
                .unwrap()
                .credential_id
                .as_deref(),
            Some(cid_v2.as_str())
        );
        assert_eq!(secrets.get(&cid_v2).unwrap().as_deref(), Some(key_v2));
        conn.execute_batch("DROP TRIGGER fail_profile_insert;")
            .unwrap();

        // (c) delete_translation_profile keeps SQLite row when SecretStore::delete fails; succeeds on retry.
        secrets
            .fail_delete
            .store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(runtime.delete_translation_profile("ds").is_err());
        assert!(runtime
            .sqlite
            .load_translation_profile("ds")
            .unwrap()
            .is_some());
        assert_eq!(secrets.get(&cid_v2).unwrap().as_deref(), Some(key_v2));

        secrets
            .fail_delete
            .store(false, std::sync::atomic::Ordering::SeqCst);
        assert!(runtime.delete_translation_profile("ds").unwrap());
        assert!(runtime
            .sqlite
            .load_translation_profile("ds")
            .unwrap()
            .is_none());
        assert_eq!(secrets.get(&cid_v2).unwrap(), None);
    }

    #[tokio::test]
    async fn m3b_major1_app_runtime_resume_rejects_video_plus_subtitle_job_and_preserves_checkpoint(
    ) {
        let py = env::var_os("HINOMO_PYTHON")
            .map(PathBuf::from)
            .unwrap_or_else(|| "python".into());
        let py_ok = std::process::Command::new(&py)
            .args(["-c", "import av, cv2, numpy"])
            .output()
            .is_ok_and(|o| o.status.success());
        let ff_ok = std::process::Command::new("ffmpeg")
            .arg("-version")
            .output()
            .is_ok_and(|o| o.status.success());
        assert!(
            py_ok && ff_ok,
            "requires ffmpeg and HINOMO_PYTHON with av, cv2, numpy"
        );

        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("app_major1.mp4");
        let output_dir = dir.path().join("outputs");
        fs::create_dir(&output_dir).unwrap();
        make_m3b_av_source(&source, 3);

        let engines_dir = test_engines_dir();
        let mut overrides = HashMap::new();
        overrides.insert(
            WATERMARK_LAMA_ENGINE_ID.to_owned(),
            EngineCommand {
                program: py.clone(),
                args: vec![engines_dir
                    .join("watermark-lama/entrypoint.py")
                    .into_os_string()],
            },
        );
        overrides.insert(
            MOSAIC_KUKKIRI_KIYO_V4_ENGINE_ID.to_owned(),
            EngineCommand {
                program: py.clone(),
                args: vec![engines_dir
                    .join("mosaic-kukkiri-kiyo-v4/entrypoint.py")
                    .into_os_string()],
            },
        );
        overrides.insert(
            STT_KOTOBA_WHISPER_ENGINE_ID.to_owned(),
            EngineCommand {
                program: py,
                args: vec![engines_dir
                    .join("stt-kotoba-whisper/entrypoint.py")
                    .into_os_string()],
            },
        );

        let runtime = AppRuntime::new_with_services(
            dir.path().join("data"),
            engines_dir,
            Arc::new(ReadyGpu),
            Arc::new(StubUv),
            MediaTools::default(),
            None,
            Arc::new(MemorySecretStore::default()),
            Arc::new(DisabledTranslationTransport),
        )
        .unwrap()
        .with_engine_command_overrides(overrides);

        let (tx, mut rx) = mpsc::unbounded_channel();
        let submitted = runtime
            .submit_job(
                SubmitJobInput {
                    checkpoint_mode: Default::default(),
                    source_path: source,
                    output_directory: output_dir,
                    clip_range: Some(ClipRangeInput {
                        start_ms: 0,
                        end_ms: 1200,
                    }),
                    stages: vec![
                        VideoStageInput::WatermarkRemoval {
                            keep_zones: Default::default(),
                            auto_detect: Default::default(),
                            neighbor_length: Default::default(),
                            ref_stride: Default::default(),
                            subvideo_length: Default::default(),
                            raft_iter: Default::default(),
                            mask_dilation: Default::default(),
                            fp16: Default::default(),
                            engine_id: WATERMARK_LAMA_ENGINE_ID.into(),
                            mask_regions: vec![[0.5, 0.5, 0.3, 0.2]],
                            crop_padding: Some(16),
                            chunk_frames: None,
                            max_img_size: None,
                            num_inference_steps: None,
                            model_path: None,
                            dry_run_inpaint: true,
                        },
                        VideoStageInput::MosaicRestoration {
                            engine_id: MOSAIC_KUKKIRI_KIYO_V4_ENGINE_ID.into(),
                            model: Some("kiyo-v4".into()),
                            sensitivity: Some("high".into()),
                            staged_mode: None,
                            staged_passes: None,
                            min_free_vram_mb: None,
                            skip_check: false,
                            dry_run_restore: false,
                        },
                    ],
                    hardware_tier: None,
                    mask_regions: vec![[0.5, 0.5, 0.3, 0.2]],
                    crop_padding: 16,
                    codec: NvencCodec::Hevc,
                    private_mode: false,
                    dry_run_inpaint: true,
                    subtitle: Some(SubtitleJobInput {
                        stt_engine_id: STT_KOTOBA_WHISPER_ENGINE_ID.into(),
                        source_language: "ja".into(),
                        target_language: "ko".into(),
                        dry_run_stt: true,
                        remote_profile_id: None,
                        local_profile_id: None,
                        local_only: false,
                        local_required_vram_mb: 0,
                        dictionary_name: None,
                        write_srt: true,
                        dual_subtitles: true,
                        soft_mux: true,
                        approve_private_remote: false,
                        approved_private_remote_origin: None,
                        private_remote_approval_id: None,
                        chunk_lines: None,
                    }),
                },
                move |event| {
                    let _ = tx.send(event);
                },
            )
            .unwrap();

        let mut terminal = None;
        while let Some(event) = tokio::time::timeout(Duration::from_secs(60), rx.recv())
            .await
            .unwrap()
        {
            if event.state != "running" {
                terminal = Some(event);
                break;
            }
        }
        let terminal = terminal.expect("missing terminal event");
        assert_eq!(terminal.state, "failed");
        assert!(!terminal.resumable);

        let cp_before = runtime.sqlite.checkpoints(&submitted.id).unwrap();
        assert_eq!(cp_before.len(), 1);
        assert_eq!(cp_before[0].stage_id, "watermark-removal");

        let listed = runtime
            .list_jobs()
            .unwrap()
            .into_iter()
            .find(|j| j.id == submitted.id)
            .unwrap();
        assert!(!listed.resumable);

        let err = runtime.resume_job(&submitted.id, |_| {}).unwrap_err();
        assert!(err.contains("not resumable"), "unexpected error: {err}");
        assert_eq!(
            runtime.sqlite.checkpoints(&submitted.id).unwrap(),
            cp_before
        );
    }

    #[tokio::test]
    async fn m4_detect_hardware_tier_returns_all_nine_video_engine_presets() {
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
        let detected = runtime.detect_hardware_tier().await;
        for engine_id in [
            WATERMARK_PROPAINTERX_ENGINE_ID,
            UPSCALE_FLASHVSR_PLUS_ENGINE_ID,
            WATERMARK_LAMA_ENGINE_ID,
            WATERMARK_DIFFUERASER_ENGINE_ID,
            MOSAIC_KUKKIRI_KIYO_V4_ENGINE_ID,
            MOSAIC_KUKKIRI_LTX_ENGINE_ID,
            UPSCALE_TSPAN_ENGINE_ID,
            UPSCALE_SEEDVR2_3B_ENGINE_ID,
            UPSCALE_SEEDVR2_7B_ENGINE_ID,
        ] {
            assert!(
                detected.recommended_params.contains_key(engine_id),
                "missing preset for {engine_id}"
            );
            assert!(
                !detected.recommended_params[engine_id].is_empty(),
                "empty preset for {engine_id}"
            );
        }
        assert_eq!(
            detected.recommended_params[WATERMARK_DIFFUERASER_ENGINE_ID]["chunk_frames"],
            16
        );
        assert_eq!(
            detected.recommended_params[MOSAIC_KUKKIRI_LTX_ENGINE_ID]["model"],
            "kiyo-ltx-v1.2"
        );
        assert_eq!(
            detected.recommended_params[UPSCALE_SEEDVR2_7B_ENGINE_ID]["blocks_to_swap"],
            16
        );
    }

    #[test]
    fn m4_build_stage_specs_validates_diffusion_engines_and_4n_plus_1_batch_size() {
        let dir = tempfile::tempdir().unwrap();
        let engines_dir = test_engines_dir();
        let py = python_for_tests();
        let mut overrides = HashMap::new();
        for id in [
            WATERMARK_DIFFUERASER_ENGINE_ID,
            MOSAIC_KUKKIRI_LTX_ENGINE_ID,
            UPSCALE_SEEDVR2_3B_ENGINE_ID,
            UPSCALE_SEEDVR2_7B_ENGINE_ID,
        ] {
            overrides.insert(
                id.to_owned(),
                EngineCommand {
                    program: py.clone(),
                    args: vec![engines_dir.join(id).join("entrypoint.py").into_os_string()],
                },
            );
        }
        let runtime = AppRuntime::new(
            dir.path().join("data"),
            engines_dir,
            Arc::new(ReadyGpu),
            Arc::new(StubUv),
            MediaTools::default(),
            None,
        )
        .unwrap()
        .with_engine_command_overrides(overrides);

        let base_input = |stages: Vec<VideoStageInput>| SubmitJobInput {
            checkpoint_mode: Default::default(),
            source_path: dir.path().join("src.mp4"),
            output_directory: dir.path().join("out"),
            clip_range: None,
            stages,
            hardware_tier: Some(HardwareTier::Gb16),
            mask_regions: Vec::new(),
            crop_padding: 64,
            codec: NvencCodec::Hevc,
            private_mode: false,
            dry_run_inpaint: false,
            subtitle: None,
        };

        let (_, specs_3b) = runtime
            .build_stage_specs(&base_input(vec![
                VideoStageInput::WatermarkRemoval {
                    keep_zones: Default::default(),
                    auto_detect: Default::default(),
                    neighbor_length: Default::default(),
                    ref_stride: Default::default(),
                    subvideo_length: Default::default(),
                    raft_iter: Default::default(),
                    mask_dilation: Default::default(),
                    fp16: Default::default(),
                    engine_id: WATERMARK_DIFFUERASER_ENGINE_ID.into(),
                    mask_regions: vec![[0.1, 0.1, 0.2, 0.2]],
                    crop_padding: Some(32),
                    chunk_frames: Some(12),
                    max_img_size: Some(720),
                    num_inference_steps: Some(4),
                    model_path: None,
                    dry_run_inpaint: true,
                },
                VideoStageInput::MosaicRestoration {
                    engine_id: MOSAIC_KUKKIRI_LTX_ENGINE_ID.into(),
                    model: None,
                    sensitivity: Some("medium".into()),
                    staged_mode: Some("staged".into()),
                    staged_passes: Some(3),
                    min_free_vram_mb: Some(7680),
                    skip_check: true,
                    dry_run_restore: true,
                },
                VideoStageInput::Upscaling {
                    mode: Default::default(),
                    sparse_ratio: Default::default(),
                    local_range: Default::default(),
                    color_fix: Default::default(),
                    engine_id: UPSCALE_SEEDVR2_3B_ENGINE_ID.into(),
                    scale: Some(2),
                    tile_size: None,
                    tile_overlap: None,
                    precision: Some("fp8".into()),
                    attention: Some("sdpa".into()),
                    color_correction: Some("lab".into()),
                    vae_encode_tile_size: Some(512),
                    vae_decode_tile_size: Some(512),
                    vae_overlap: Some(64),
                    batch_size: Some(5),
                    blocks_to_swap: Some(0),
                    model_path: None,
                    dry_run_upscale: true,
                },
            ]))
            .unwrap();
        assert_eq!(
            specs_3b[0].artifact_name,
            Some(PathBuf::from("watermark-diffueraser.mkv"))
        );
        assert_eq!(
            specs_3b[1].artifact_name,
            Some(PathBuf::from("mosaic-kukkiri-kiyo-ltx-v12.mkv"))
        );
        assert_eq!(specs_3b[1].params["model"], "kiyo-ltx-v1.2");
        assert_eq!(specs_3b[1].params["skip_check"], true);
        assert_eq!(
            specs_3b[2].artifact_name,
            Some(PathBuf::from("upscale-seedvr2-3b.mkv"))
        );

        let (_, specs_7b) = runtime
            .build_stage_specs(&base_input(vec![VideoStageInput::Upscaling {
                mode: Default::default(),
                sparse_ratio: Default::default(),
                local_range: Default::default(),
                color_fix: Default::default(),
                engine_id: UPSCALE_SEEDVR2_7B_ENGINE_ID.into(),
                scale: Some(2),
                tile_size: None,
                tile_overlap: None,
                precision: None,
                attention: None,
                color_correction: None,
                vae_encode_tile_size: Some(512),
                vae_decode_tile_size: Some(512),
                vae_overlap: Some(64),
                batch_size: Some(1),
                blocks_to_swap: Some(16),
                model_path: None,
                dry_run_upscale: true,
            }]))
            .unwrap();
        assert_eq!(
            specs_7b[0].artifact_name,
            Some(PathBuf::from("upscale-seedvr2-7b.mkv"))
        );

        // Reject invalid 4n+1 batch sizes for both SeedVR2 3B and 7B.
        for engine_id in [UPSCALE_SEEDVR2_3B_ENGINE_ID, UPSCALE_SEEDVR2_7B_ENGINE_ID] {
            let err = runtime
                .build_stage_specs(&base_input(vec![VideoStageInput::Upscaling {
                    mode: Default::default(),
                    sparse_ratio: Default::default(),
                    local_range: Default::default(),
                    color_fix: Default::default(),
                    engine_id: engine_id.into(),
                    scale: Some(2),
                    tile_size: None,
                    tile_overlap: None,
                    precision: None,
                    attention: None,
                    color_correction: None,
                    vae_encode_tile_size: Some(512),
                    vae_decode_tile_size: Some(512),
                    vae_overlap: Some(64),
                    batch_size: Some(4),
                    blocks_to_swap: Some(0),
                    model_path: None,
                    dry_run_upscale: true,
                }]))
                .unwrap_err();
            assert!(err.contains("4n+1"), "expected 4n+1 error, got: {err}");
        }

        // Legacy JSON payloads without new optional fields still deserialize cleanly.
        let legacy: VideoStageInput = serde_json::from_str(
            r#"{"stage":"upscaling","engine_id":"upscale-tspan","scale":2,"dry_run_upscale":true}"#,
        )
        .unwrap();
        assert!(matches!(legacy, VideoStageInput::Upscaling { .. }));
        let legacy_mosaic: VideoStageInput = serde_json::from_str(
            r#"{"stage":"mosaic_restoration","engine_id":"mosaic-kukkiri-kiyo-v4","dry_run_restore":true}"#,
        )
        .unwrap();
        assert!(matches!(
            legacy_mosaic,
            VideoStageInput::MosaicRestoration {
                skip_check: false,
                ..
            }
        ));
    }

    #[tokio::test]
    async fn m4_submit_job_dry_run_e2e_diffueraser_ltx_seedvr2() {
        if !lama_deps_available() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("m4_source.mp4");
        let output_dir = dir.path().join("outputs");
        fs::create_dir(&output_dir).unwrap();
        make_test_video(&source, 1);

        let engines_dir = test_engines_dir();
        let py = python_for_tests();
        let mut overrides = HashMap::new();
        for id in [
            WATERMARK_DIFFUERASER_ENGINE_ID,
            MOSAIC_KUKKIRI_LTX_ENGINE_ID,
            UPSCALE_SEEDVR2_3B_ENGINE_ID,
            UPSCALE_SEEDVR2_7B_ENGINE_ID,
        ] {
            overrides.insert(
                id.to_owned(),
                EngineCommand {
                    program: py.clone(),
                    args: vec![engines_dir.join(id).join("entrypoint.py").into_os_string()],
                },
            );
        }
        let runtime = AppRuntime::new(
            dir.path().join("data"),
            engines_dir,
            Arc::new(ReadyGpu),
            Arc::new(StubUv),
            MediaTools::default(),
            None,
        )
        .unwrap()
        .with_engine_command_overrides(overrides);

        let (tx, mut rx) = mpsc::unbounded_channel();
        runtime
            .submit_job(
                SubmitJobInput {
                    checkpoint_mode: Default::default(),
                    source_path: source,
                    output_directory: output_dir,
                    clip_range: Some(ClipRangeInput {
                        start_ms: 0,
                        end_ms: 600,
                    }),
                    stages: vec![
                        VideoStageInput::WatermarkRemoval {
                            keep_zones: Default::default(),
                            auto_detect: Default::default(),
                            neighbor_length: Default::default(),
                            ref_stride: Default::default(),
                            subvideo_length: Default::default(),
                            raft_iter: Default::default(),
                            mask_dilation: Default::default(),
                            fp16: Default::default(),
                            engine_id: WATERMARK_DIFFUERASER_ENGINE_ID.into(),
                            mask_regions: vec![[0.5, 0.5, 0.3, 0.2]],
                            crop_padding: Some(16),
                            chunk_frames: Some(4),
                            max_img_size: Some(512),
                            num_inference_steps: Some(2),
                            model_path: None,
                            dry_run_inpaint: true,
                        },
                        VideoStageInput::MosaicRestoration {
                            engine_id: MOSAIC_KUKKIRI_LTX_ENGINE_ID.into(),
                            model: Some("kiyo-ltx-v1.2".into()),
                            sensitivity: Some("high".into()),
                            staged_mode: Some("staged".into()),
                            staged_passes: Some(3),
                            min_free_vram_mb: Some(7680),
                            skip_check: true,
                            dry_run_restore: true,
                        },
                        VideoStageInput::Upscaling {
                            mode: Default::default(),
                            sparse_ratio: Default::default(),
                            local_range: Default::default(),
                            color_fix: Default::default(),
                            engine_id: UPSCALE_SEEDVR2_3B_ENGINE_ID.into(),
                            scale: Some(2),
                            tile_size: None,
                            tile_overlap: None,
                            precision: Some("fp8".into()),
                            attention: Some("sdpa".into()),
                            color_correction: Some("lab".into()),
                            vae_encode_tile_size: Some(512),
                            vae_decode_tile_size: Some(512),
                            vae_overlap: Some(64),
                            batch_size: Some(5),
                            blocks_to_swap: Some(0),
                            model_path: None,
                            dry_run_upscale: true,
                        },
                    ],
                    hardware_tier: Some(HardwareTier::Gb16),
                    mask_regions: Vec::new(),
                    crop_padding: 64,
                    codec: NvencCodec::Hevc,
                    private_mode: false,
                    dry_run_inpaint: false,
                    subtitle: None,
                },
                move |event| {
                    let _ = tx.send(event);
                },
            )
            .unwrap();

        let mut terminal = None;
        while let Some(event) = tokio::time::timeout(Duration::from_secs(60), rx.recv())
            .await
            .expect("timed out waiting for M4 dry-run E2E job")
        {
            if event.state != "running" {
                terminal = Some(event);
                break;
            }
        }
        let terminal = terminal.expect("missing terminal event");
        assert_eq!(terminal.state, "completed", "{terminal:?}");
        let info = MediaTools::default()
            .probe(&terminal.outputs[0].path)
            .unwrap();
        assert_eq!((info.width, info.height), (320, 240));
        assert_eq!(info.audio_codecs, vec!["aac"]);
    }
}
