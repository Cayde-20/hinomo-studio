export type Stage =
  | "watermark_removal"
  | "mosaic_restoration"
  | "upscaling"
  | "speech_recognition"
  | "subtitle_translation";

export type ResourceKind = "gpu" | "io";

export type NvencCodec = "hevc" | "av1" | "h264";

export type NormalizedMaskRegion = [number, number, number, number];

export interface FrameRate {
  numerator: number;
  denominator: number;
}

export interface MediaInfo {
  width: number;
  height: number;
  frame_rate: FrameRate;
  duration_seconds: number;
  video_codec: string;
  audio_codecs: string[];
}

export interface ProbeMediaResponse {
  path: string;
  media_info: MediaInfo;
  preview_frame_data_url: string;
  preview_timestamp_ms: number;
}

export interface FrameResponse {
  timestamp_ms: number;
  data_url: string;
}

export interface EngineCatalogItem {
  id: string;
  stage: Stage;
  display_name: string;
  license: string;
  non_commercial: boolean;
  byob: boolean;
  resource_kind: ResourceKind;
  min_vram_mb: number;
  entrypoint: string | null;
  installable: boolean;
  installed: boolean;
  disk_bytes: number;
  venv_path: string | null;
  byob_path: string | null;
}

export interface EngineInstallStatus {
  engine_id: string;
  installed: boolean;
  venv_path: string | null;
  disk_bytes: number;
  license: string;
  non_commercial: boolean;
  byob: boolean;
  byob_path: string | null;
}

export type InstallPhase =
  | "preparing_uv"
  | "creating_environment"
  | "installing_packages"
  | "finalizing";

export interface EngineInstallProgressEvent {
  engine_id: string;
  phase: InstallPhase;
  message: string;
}

export interface ClipRangeInput {
  start_ms: number;
  end_ms: number;
}

export interface PreviewSampleInput {
  source_path: string;
  start_ms: number;
  end_ms: number;
  mask_regions: NormalizedMaskRegion[];
  crop_padding: number;
  dry_run_inpaint: boolean;
  private_mode: boolean;
  frame_samples: number;
}

export interface PreviewFramePair {
  timestamp_ms: number;
  before_data_url: string;
  after_data_url: string;
}

export interface PreviewSampleResponse {
  start_ms: number;
  end_ms: number;
  width: number;
  height: number;
  frames: PreviewFramePair[];
}

export interface OutputArtifact {
  kind: "video" | "subtitle_track";
  path: string;
}

export interface SubmitJobInput {
  source_path: string;
  output_directory: string;
  clip_range: ClipRangeInput | null;
  mask_regions: NormalizedMaskRegion[];
  crop_padding: number;
  codec: NvencCodec;
  private_mode: boolean;
  dry_run_inpaint: boolean;
}

export interface JobSummary {
  id: string;
  source_media: string;
  output_directory: string;
  state: string;
  phase: string;
  completed: number;
  total: number;
  message: string | null;
  outputs: OutputArtifact[];
  private_mode: boolean;
  codec: NvencCodec | null;
  failure: string | null;
}

export interface JobProgressEvent {
  job_id: string;
  state: string;
  phase: string;
  completed: number;
  total: number;
  message: string | null;
  outputs: OutputArtifact[];
  failure: string | null;
  private_mode: boolean;
}
