use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum DomainError {
    #[error("Clip Range must have an end after its start")]
    InvalidClipRange,
    #[error("Stage Order may contain each video Stage at most once")]
    InvalidStageOrder,
    #[error("Preview Sample must be between 1 and 5 seconds")]
    InvalidPreviewSample,
    #[error("Source Media and output paths must be distinct and nonempty")]
    InvalidMediaPaths,
    #[error("Mask Region must have positive dimensions and fit within pixel coordinates")]
    InvalidMaskRegion,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "PathBuf")]
pub struct SourceMedia(PathBuf);

impl SourceMedia {
    pub fn new(path: impl Into<PathBuf>) -> Result<Self, DomainError> {
        let path = path.into();
        if path.as_os_str().is_empty() {
            return Err(DomainError::InvalidMediaPaths);
        }
        Ok(Self(path))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl TryFrom<PathBuf> for SourceMedia {
    type Error = DomainError;

    fn try_from(path: PathBuf) -> Result<Self, Self::Error> {
        Self::new(path)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "ClipRangeFields")]
pub struct ClipRange {
    start_ms: u64,
    end_ms: u64,
}

#[derive(Deserialize)]
struct ClipRangeFields {
    start_ms: u64,
    end_ms: u64,
}

impl TryFrom<ClipRangeFields> for ClipRange {
    type Error = DomainError;

    fn try_from(fields: ClipRangeFields) -> Result<Self, Self::Error> {
        Self::new(fields.start_ms, fields.end_ms)
    }
}

impl ClipRange {
    pub fn new(start_ms: u64, end_ms: u64) -> Result<Self, DomainError> {
        if end_ms <= start_ms {
            return Err(DomainError::InvalidClipRange);
        }
        Ok(Self { start_ms, end_ms })
    }

    pub fn start_ms(self) -> u64 {
        self.start_ms
    }

    pub fn end_ms(self) -> u64 {
        self.end_ms
    }

    pub fn duration_ms(self) -> u64 {
        self.end_ms - self.start_ms
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    WatermarkRemoval,
    MosaicRestoration,
    Upscaling,
    SpeechRecognition,
    SubtitleTranslation,
}

impl Stage {
    pub fn is_video(self) -> bool {
        matches!(
            self,
            Self::WatermarkRemoval | Self::MosaicRestoration | Self::Upscaling
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<Stage>", into = "Vec<Stage>")]
pub struct StageOrder(Vec<Stage>);

impl Default for StageOrder {
    fn default() -> Self {
        Self(vec![
            Stage::WatermarkRemoval,
            Stage::MosaicRestoration,
            Stage::Upscaling,
        ])
    }
}

impl StageOrder {
    pub fn new(stages: Vec<Stage>) -> Result<Self, DomainError> {
        for (index, stage) in stages.iter().enumerate() {
            if !stage.is_video() || stages[..index].contains(stage) {
                return Err(DomainError::InvalidStageOrder);
            }
        }
        Ok(Self(stages))
    }

    pub fn stages(&self) -> &[Stage] {
        &self.0
    }
}

impl TryFrom<Vec<Stage>> for StageOrder {
    type Error = DomainError;

    fn try_from(stages: Vec<Stage>) -> Result<Self, Self::Error> {
        Self::new(stages)
    }
}

impl From<StageOrder> for Vec<Stage> {
    fn from(order: StageOrder) -> Self {
        order.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Engine {
    pub id: String,
    pub stage: Stage,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    pub source_media: SourceMedia,
    pub clip_range: Option<ClipRange>,
    pub stage_order: StageOrder,
    pub output_directory: PathBuf,
    pub private_mode: PrivateMode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkpoint {
    pub stage: Stage,
    pub path: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputArtifactKind {
    Video,
    SubtitleTrack,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputArtifact {
    pub kind: OutputArtifactKind,
    pub path: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "MaskRegionFields")]
pub struct MaskRegion {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

#[derive(Deserialize)]
struct MaskRegionFields {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

impl TryFrom<MaskRegionFields> for MaskRegion {
    type Error = DomainError;

    fn try_from(fields: MaskRegionFields) -> Result<Self, Self::Error> {
        Self::new(fields.x, fields.y, fields.width, fields.height)
    }
}

impl MaskRegion {
    pub fn new(x: u32, y: u32, width: u32, height: u32) -> Result<Self, DomainError> {
        if width == 0
            || height == 0
            || x.checked_add(width).is_none()
            || y.checked_add(height).is_none()
        {
            return Err(DomainError::InvalidMaskRegion);
        }
        Ok(Self {
            x,
            y,
            width,
            height,
        })
    }

    pub fn fits(self, width: u32, height: u32) -> bool {
        self.x + self.width <= width && self.y + self.height <= height
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MaskPreset {
    pub name: String,
    pub regions: Vec<MaskRegion>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "ClipRange", into = "ClipRange")]
pub struct PreviewSample(ClipRange);

impl PreviewSample {
    pub fn new(range: ClipRange) -> Result<Self, DomainError> {
        if !(1000..=5000).contains(&range.duration_ms()) {
            return Err(DomainError::InvalidPreviewSample);
        }
        Ok(Self(range))
    }

    pub fn range(self) -> ClipRange {
        self.0
    }
}

impl TryFrom<ClipRange> for PreviewSample {
    type Error = DomainError;

    fn try_from(range: ClipRange) -> Result<Self, Self::Error> {
        Self::new(range)
    }
}

impl From<PreviewSample> for ClipRange {
    fn from(sample: PreviewSample) -> Self {
        sample.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubtitleCue {
    pub range: ClipRange,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubtitleTrack {
    pub language: String,
    pub cues: Vec<SubtitleCue>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TranslationLocation {
    Local,
    Remote,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranslationProfile {
    pub name: String,
    pub provider: String,
    pub location: TranslationLocation,
    pub fallback_priority: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TermEntry {
    pub source: String,
    pub target: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TermDictionary {
    pub entries: Vec<TermEntry>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PrivateMode(pub bool);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HardwareTier {
    Below8Gb,
    Gb8,
    Gb12,
    Gb16,
    Gb24Plus,
}

impl HardwareTier {
    pub fn from_vram_mb(available_mb: u64) -> Self {
        match available_mb {
            0..=7999 => Self::Below8Gb,
            8000..=11999 => Self::Gb8,
            12000..=15999 => Self::Gb12,
            16000..=23999 => Self::Gb16,
            _ => Self::Gb24Plus,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OomParameters {
    pub tile_size: Option<u32>,
    pub vae_encode_tile_size: Option<u32>,
    pub vae_decode_tile_size: Option<u32>,
    pub batch_size: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OomBackoffDelta {
    pub before: OomParameters,
    pub after: OomParameters,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BatchConstraint {
    #[default]
    Any,
    FourNPlusOne,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OomDecision {
    Retry(OomBackoffDelta),
    Fail,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct OomBackoffPolicy {
    pub batch_constraint: BatchConstraint,
}

impl OomBackoffPolicy {
    pub fn effective_params(
        defaults: &serde_json::Map<String, serde_json::Value>,
        specified: &serde_json::Map<String, serde_json::Value>,
    ) -> serde_json::Map<String, serde_json::Value> {
        let mut effective = defaults.clone();
        effective.extend(specified.clone());
        effective
    }

    pub fn with_effective_constraint(
        mut self,
        params: &serde_json::Map<String, serde_json::Value>,
    ) -> Self {
        if params
            .get("batch_constraint")
            .and_then(serde_json::Value::as_str)
            == Some("4n+1")
        {
            self.batch_constraint = BatchConstraint::FourNPlusOne;
        }
        self
    }

    pub fn after_oom(self, attempt: u32, params: OomParameters) -> OomDecision {
        if attempt != 1 {
            return OomDecision::Fail;
        }
        let halve = |value: u32| if value > 1 { value / 2 } else { value };
        let batch_size = params.batch_size.map(|value| {
            let reduced = halve(value);
            match self.batch_constraint {
                BatchConstraint::Any => reduced,
                BatchConstraint::FourNPlusOne if reduced > 0 => 1 + ((reduced - 1) / 4) * 4,
                BatchConstraint::FourNPlusOne => 0,
            }
        });
        let after = OomParameters {
            tile_size: params.tile_size.map(halve),
            vae_encode_tile_size: params.vae_encode_tile_size.map(halve),
            vae_decode_tile_size: params.vae_decode_tile_size.map(halve),
            batch_size,
        };
        if after == params {
            OomDecision::Fail
        } else {
            OomDecision::Retry(OomBackoffDelta {
                before: params,
                after,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_stage_order_and_user_reordering() {
        assert_eq!(
            StageOrder::default().stages(),
            &[
                Stage::WatermarkRemoval,
                Stage::MosaicRestoration,
                Stage::Upscaling
            ]
        );
        let stages = vec![Stage::Upscaling, Stage::WatermarkRemoval];
        assert_eq!(StageOrder::new(stages.clone()).unwrap().stages(), stages);
        assert!(StageOrder::new(vec![Stage::Upscaling; 2]).is_err());
        assert!(StageOrder::new(vec![Stage::SpeechRecognition]).is_err());
        assert!(serde_json::from_str::<StageOrder>(r#"["upscaling","upscaling"]"#).is_err());
    }

    #[test]
    fn clip_and_preview_ranges_are_validated_even_when_deserialized() {
        assert!(ClipRange::new(200, 200).is_err());
        assert!(serde_json::from_str::<ClipRange>(r#"{"start_ms":200,"end_ms":100}"#).is_err());
        assert!(PreviewSample::new(ClipRange::new(0, 999).unwrap()).is_err());
        assert!(PreviewSample::new(ClipRange::new(0, 5001).unwrap()).is_err());
        assert_eq!(
            PreviewSample::new(ClipRange::new(500, 5500).unwrap())
                .unwrap()
                .range()
                .duration_ms(),
            5000
        );
    }

    #[test]
    fn hardware_tier_uses_available_memory() {
        for (mb, tier) in [
            (7999, HardwareTier::Below8Gb),
            (8000, HardwareTier::Gb8),
            (12000, HardwareTier::Gb12),
            (16000, HardwareTier::Gb16),
            (16303, HardwareTier::Gb16),
            (24000, HardwareTier::Gb24Plus),
        ] {
            assert_eq!(HardwareTier::from_vram_mb(mb), tier);
        }
    }

    #[test]
    fn oom_retries_once_and_preserves_seedvr2_batch_constraint() {
        let params = OomParameters {
            tile_size: Some(512),
            vae_encode_tile_size: Some(512),
            vae_decode_tile_size: Some(512),
            batch_size: Some(5),
        };
        let policy = OomBackoffPolicy {
            batch_constraint: BatchConstraint::FourNPlusOne,
        };
        assert_eq!(
            policy.after_oom(1, params),
            OomDecision::Retry(OomBackoffDelta {
                before: params,
                after: OomParameters {
                    tile_size: Some(256),
                    vae_encode_tile_size: Some(256),
                    vae_decode_tile_size: Some(256),
                    batch_size: Some(1)
                }
            })
        );
        assert_eq!(policy.after_oom(2, params), OomDecision::Fail);
    }

    #[test]
    fn oom_cannot_retry_without_a_real_reduction() {
        for params in [
            OomParameters {
                tile_size: None,
                vae_encode_tile_size: None,
                vae_decode_tile_size: None,
                batch_size: None,
            },
            OomParameters {
                tile_size: Some(0),
                vae_encode_tile_size: Some(1),
                vae_decode_tile_size: None,
                batch_size: Some(1),
            },
        ] {
            assert_eq!(
                OomBackoffPolicy::default().after_oom(1, params),
                OomDecision::Fail
            );
        }
    }

    #[test]
    fn mask_regions_cannot_overflow() {
        assert!(MaskRegion::new(u32::MAX, 0, 1, 1).is_err());
        assert!(MaskRegion::new(10, 10, 0, 10).is_err());
        assert!(MaskRegion::new(10, 10, 20, 20).unwrap().fits(30, 30));
    }
}
