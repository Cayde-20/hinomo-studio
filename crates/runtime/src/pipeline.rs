use crate::{
    privacy::PrivateWorkspaces,
    scheduler::{JobRequest, VideoStage},
    supervisor::{
        ArtifactValidation, AttemptDisposition, AttemptRequest, EngineCommand, Supervisor,
        SupervisorError,
    },
};
use hinomo_core::{
    domain::{
        ClipRange, Job, OomBackoffPolicy, PreviewSample, PrivateMode, SourceMedia, Stage,
        StageOrder,
    },
    ipc::RunSpec,
};
use hinomo_media::{ArtifactExpectation, MediaError, MediaTools};
use serde_json::{json, Map, Value};
use std::{
    num::NonZeroU32,
    path::{Path, PathBuf},
};
use thiserror::Error;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub const WATERMARK_LAMA_ENGINE_ID: &str = "watermark-lama";

#[derive(Debug, Error)]
pub enum PipelineError {
    #[error("mask_regions must contain at least one valid normalized [x, y, w, h] region within 0..=1 bounds")]
    InvalidMaskRegions,
    #[error("GPU ownership could not be safely released")]
    GpuUnavailable,
    #[error("invalid domain input: {0}")]
    Domain(#[from] hinomo_core::domain::DomainError),
    #[error("media operation failed: {0}")]
    Media(#[from] MediaError),
    #[error("Engine execution failed: {0}")]
    Supervisor(#[from] SupervisorError),
    #[error("Engine stage failed ({code}): {message}")]
    EngineFailed { code: String, message: String },
    #[error("preview execution cancelled")]
    Cancelled,
    #[error("workspace I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("background task failed")]
    TaskJoin,
}

#[derive(Debug, Clone)]
pub struct WatermarkLamaParams {
    pub mask_regions: Vec<[f64; 4]>,
    pub crop_padding: u32,
    pub dry_run_inpaint: bool,
}

impl WatermarkLamaParams {
    pub fn validate(&self) -> Result<(), PipelineError> {
        if self.mask_regions.is_empty() {
            return Err(PipelineError::InvalidMaskRegions);
        }
        for &[x, y, w, h] in &self.mask_regions {
            if ![x, y, w, h]
                .into_iter()
                .all(|value| value.is_finite() && (0.0..=1.0).contains(&value))
                || w <= 0.0
                || h <= 0.0
                || x + w > 1.0
                || y + h > 1.0
            {
                return Err(PipelineError::InvalidMaskRegions);
            }
        }
        Ok(())
    }

    pub fn to_ipc_params(&self) -> Result<Map<String, Value>, PipelineError> {
        self.validate()?;
        let mut params = Map::new();
        params.insert("mask_regions".into(), json!(self.mask_regions));
        params.insert("crop_padding".into(), json!(self.crop_padding));
        params.insert("dry_run_inpaint".into(), json!(self.dry_run_inpaint));
        Ok(params)
    }
}

#[derive(Debug, Clone)]
pub struct PreviewSampleRequest {
    pub source_media: SourceMedia,
    pub sample: PreviewSample,
    pub engine_command: EngineCommand,
    pub params: WatermarkLamaParams,
    pub private_mode: PrivateMode,
    pub frame_samples: usize,
}

#[derive(Debug, Clone)]
pub struct PreviewFramePair {
    pub timestamp_ms: u64,
    pub before_png: Vec<u8>,
    pub after_png: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct PreviewSampleResult {
    pub start_ms: u64,
    pub end_ms: u64,
    pub width: u32,
    pub height: u32,
    pub frames: Vec<PreviewFramePair>,
}

#[derive(Debug, Clone)]
pub struct WatermarkLamaJobSpec {
    pub job_id: String,
    pub source_media: SourceMedia,
    pub clip_range: Option<ClipRange>,
    pub output_directory: PathBuf,
    pub private_mode: PrivateMode,
    pub engine_command: EngineCommand,
    pub params: WatermarkLamaParams,
    pub priority: i32,
}

pub fn build_watermark_lama_job(spec: WatermarkLamaJobSpec) -> Result<JobRequest, PipelineError> {
    let ipc_params = spec.params.to_ipc_params()?;
    let job = Job {
        id: spec.job_id,
        source_media: spec.source_media,
        clip_range: spec.clip_range,
        stage_order: StageOrder::new(vec![Stage::WatermarkRemoval])?,
        output_directory: spec.output_directory,
        private_mode: spec.private_mode,
    };
    let stage = VideoStage {
        stage: Stage::WatermarkRemoval,
        stage_id: "watermark-removal".into(),
        engine_id: WATERMARK_LAMA_ENGINE_ID.into(),
        command: spec.engine_command,
        artifact_name: PathBuf::from("watermark-lama.mkv"),
        params: ipc_params,
        backoff: OomBackoffPolicy::default(),
        required_vram_mb: 0,
        validation: ArtifactValidation::Media(ArtifactExpectation {
            video_codec: Some("ffv1".into()),
            ..Default::default()
        }),
    };
    Ok(JobRequest {
        job,
        stages: vec![stage],
        translation: None,
        priority: spec.priority,
    })
}

#[allow(dead_code)]
pub(crate) async fn run_preview_sample(
    supervisor: &Supervisor,
    private_workspaces: &PrivateWorkspaces,
    media_tools: &MediaTools,
    request: PreviewSampleRequest,
    cancel: CancellationToken,
) -> Result<PreviewSampleResult, PipelineError> {
    let ipc_params = request.params.to_ipc_params()?;
    let range = request.sample.range();
    let mut workspace = private_workspaces.create()?;
    let preview_id = format!("preview-{}", Uuid::new_v4());
    let attempt = AttemptRequest {
        command: request.engine_command,
        job_id: preview_id,
        stage_id: "preview-watermark-lama".into(),
        spec: RunSpec {
            engine_id: WATERMARK_LAMA_ENGINE_ID.into(),
            attempt: NonZeroU32::MIN,
            source_media: request.source_media.clone(),
            output_path: PathBuf::from("preview.mkv"),
            clip_range: Some(range),
            private_mode: request.private_mode,
            params: ipc_params,
        },
        work_root: workspace.path().to_path_buf(),
        required_vram_mb: 0,
        validation: ArtifactValidation::Media(ArtifactExpectation {
            video_codec: Some("ffv1".into()),
            ..Default::default()
        }),
    };
    let report = supervisor.execute(attempt, cancel).await?;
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

    let source_path = request.source_media.path().to_path_buf();
    let after_path = artifact.path().to_path_buf();
    let tools = media_tools.clone();
    let frame_count = request.frame_samples.clamp(1, 5);
    let extracted = tokio::task::spawn_blocking(move || {
        extract_preview_pairs(&tools, &source_path, &after_path, range, frame_count)
    })
    .await
    .map_err(|_| PipelineError::TaskJoin)?;
    workspace.cleanup()?;
    extracted
}

pub(crate) fn extract_preview_pairs(
    tools: &MediaTools,
    source_path: &Path,
    after_path: &Path,
    range: ClipRange,
    frame_count: usize,
) -> Result<PreviewSampleResult, PipelineError> {
    let after_info = tools.probe(after_path)?;
    let max_offset_ms = ((after_info.duration_seconds * 1000.0).floor() as u64)
        .min(range.duration_ms())
        .saturating_sub(50);
    let offsets: Vec<u64> = if frame_count <= 1 || max_offset_ms == 0 {
        vec![max_offset_ms / 2]
    } else {
        (0..frame_count)
            .map(|index| (max_offset_ms * index as u64) / (frame_count as u64 - 1))
            .collect()
    };
    let mut frames = Vec::with_capacity(offsets.len());
    for offset_ms in offsets {
        let timestamp_ms = range.start_ms() + offset_ms;
        let before_png = tools.extract_frame_png(source_path, timestamp_ms)?;
        let after_png = tools.extract_frame_png(after_path, offset_ms)?;
        frames.push(PreviewFramePair {
            timestamp_ms,
            before_png,
            after_png,
        });
    }
    Ok(PreviewSampleResult {
        start_ms: range.start_ms(),
        end_ms: range.end_ms(),
        width: after_info.width,
        height: after_info.height,
        frames,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minor_2_mask_regions_enforce_normalized_fit_bounds() {
        let valid = WatermarkLamaParams {
            mask_regions: vec![[0.7, 0.7, 0.3, 0.3], [0.0, 0.0, 1.0, 1.0]],
            crop_padding: 64,
            dry_run_inpaint: false,
        };
        assert!(valid.validate().is_ok());

        for bad in [
            [0.8, 0.1, 0.3, 0.2],
            [0.1, 0.8, 0.2, 0.3],
            [1.0, 0.0, 0.01, 0.1],
            [0.0, 1.0, 0.1, 0.01],
        ] {
            let params = WatermarkLamaParams {
                mask_regions: vec![bad],
                crop_padding: 64,
                dry_run_inpaint: false,
            };
            assert!(
                matches!(params.validate(), Err(PipelineError::InvalidMaskRegions)),
                "{bad:?} should be rejected"
            );
        }
    }
}
