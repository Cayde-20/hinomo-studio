import type { EngineCatalogItem, FfmpegStatus, SttEngineId, SubtitleJobInput, VideoCodec } from "./types";

export const macEnabled = { watermark_removal: false, mosaic_restoration: true, upscaling: false };
export const defaultEnabled = { watermark_removal: true, mosaic_restoration: false, upscaling: false };
export const macStageHints = {
  watermark_removal: "macMask",
  mosaic_restoration: "macMosaic",
  upscaling: "macUpscale",
} as const;

export function isMacBackend(engines: EngineCatalogItem[], ffmpeg: FfmpegStatus | null) {
  return ffmpeg?.video_backend === "video_toolbox" ||
    engines.some(engine => engine.compute_backend === "apple_mps");
}

export function needsMacH264(id: string) {
  return id === "mosaic-kukkiri-kiyo-v4" || id === "mosaic-kukkiri-kiyo-ltx-v12";
}

export function isMacDiffu(engine?: EngineCatalogItem | null) {
  return engine?.compute_backend === "apple_mps" && engine.id === "watermark-diffueraser";
}

export function macExperimentHint(engine: EngineCatalogItem) {
  if (isMacDiffu(engine)) return "macDiffuWarning";
  if (engine.compute_backend !== "apple_mps") return null;
  if (engine.id === "mosaic-kukkiri-kiyo-ltx-v12") {
    return engine.unavailable_reason === "insufficient_unified_memory" ? "macLtxBlocked" : "macLtxRequirements";
  }
  return null;
}

export function exportCodecs(mac: boolean, status: FfmpegStatus | null): VideoCodec[] {
  if (!mac) return ["hevc", "av1", "h264"];
  if (!status?.available || status.video_backend !== "video_toolbox") return [];
  return (["h264", "hevc"] as const).filter(codec => status.supported_codecs?.includes(codec));
}

export function macSubtitles(sttEngineId: SttEngineId = "stt-kotoba-whisper", softMux = false): SubtitleJobInput {
  return {
    stt_engine_id: sttEngineId, source_language: "ja", target_language: "ja",
    dry_run_stt: false, remote_profile_id: null, local_profile_id: null, local_only: true,
    local_required_vram_mb: 0, dictionary_name: null, write_srt: true, dual_subtitles: false,
    soft_mux: softMux, approve_private_remote: false, approved_private_remote_origin: null,
    private_remote_approval_id: null,
  };
}

export function macVideoError(status: FfmpegStatus | null, engines: EngineCatalogItem[], needsH264: boolean, hasVideo = true) {
  if (engines.some(e => e.unavailable_reason === "insufficient_unified_memory")) return "macLtxBlocked" as const;
  if (engines.some(e => e.unavailable_reason === "missing_resources")) return "macResources" as const;
  if (engines.some(e => e.unavailable_reason === "metal_unavailable")) return "macMetalMissing" as const;
  if (!hasVideo) return null;
  if (!status?.available) return "macFfmpeg" as const;
  const codecs = exportCodecs(true, status);
  if (!codecs.length) return "macNoEncoder" as const;
  if (needsH264 && !codecs.includes("h264")) return "macVideoMissing" as const;
  return null;
}
