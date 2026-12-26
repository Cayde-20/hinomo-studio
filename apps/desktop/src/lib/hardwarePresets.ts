import type { HardwareTierInfo, SystemResourcesInfo, UpscaleEngineId, WatermarkEngineId } from "./types.ts";

export function painterPreset(info: Pick<HardwareTierInfo, "tier" | "recommended_params"> | null) {
  const preset = info?.recommended_params["watermark-propainterx"];
  const low = info?.tier === "gb8" || info?.tier === "below8_gb";
  const mid = info?.tier === "gb12";
  return {
    neighbor_length: typeof preset?.neighbor_length === "number" ? preset.neighbor_length : low ? 6 : mid ? 8 : 10,
    subvideo_length: typeof preset?.subvideo_length === "number" ? preset.subvideo_length : low ? 40 : mid ? 60 : 80,
    crop_padding: typeof preset?.crop_padding === "number" ? preset.crop_padding : low ? 32 : 64,
  };
}

export type PresetGoal = "fast" | "balanced" | "max_quality";

interface Preset {
  watermark: WatermarkEngineId;
  upscale: UpscaleEngineId;
  tile: number;
  batch: number;
  blocks: number;
}

const compact: Preset = {
  watermark: "watermark-lama",
  upscale: "upscale-tspan",
  tile: 256,
  batch: 1,
  blocks: 0,
};
const fast: Preset = { ...compact, tile: 512 };
const balanced: Preset = { ...fast, upscale: "upscale-flashvsr-plus" };
const quality: Preset = { ...balanced, upscale: "upscale-seedvr2-3b", batch: 5, blocks: 16 };
const maximum: Preset = {
  ...quality,
  watermark: "watermark-diffueraser",
  upscale: "upscale-seedvr2-7b",
  blocks: 8,
};

const matrix: Record<PresetGoal, Preset>[] = [
  { fast: compact, balanced: compact, max_quality: compact },
  { fast, balanced, max_quality: { ...quality, batch: 1 } },
  {
    fast: balanced,
    balanced: quality,
    max_quality: { ...quality, watermark: "watermark-diffueraser" },
  },
  { fast: balanced, balanced: quality, max_quality: maximum },
];

export function recommendPreset(resources: SystemResourcesInfo, goal: PresetGoal): Preset {
  const vram = Math.min(resources.total_vram_mb, resources.available_vram_mb);
  const ram = resources.total_ram_gb;
  const row =
    !resources.detected || vram < 8192 || ram < 16
      ? 0
      : vram < 12288 || ram < 24
        ? 1
        : vram < 16384 || ram < 32
          ? 2
          : 3;
  return matrix[row][goal];
}
