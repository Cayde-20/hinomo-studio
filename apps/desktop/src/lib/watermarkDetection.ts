import type { WatermarkAutoDetectInput } from "./types.ts";

export const detectionDefaults = {
  enabled: false,
  backend: "auto" as NonNullable<WatermarkAutoDetectInput["backend"]>,
  target_texts: "",
  preserve_texts: "",
  prompts: "",
  sample_interval_frames: 5,
  keep_zone_overlap_threshold: 0.15,
};

function splitList(text: string): string[] {
  return text.split(",").map(item => item.trim()).filter(Boolean);
}

export function detectionInput(value: typeof detectionDefaults, hasManualMask = false): WatermarkAutoDetectInput | null {
  if (!value.enabled) return null;
  const { prompts, target_texts, preserve_texts, ...options } = value;
  const targets = splitList(target_texts);
  const visual = splitList(prompts);
  if (options.backend === "ocr" && (!targets.length || targets.includes("re:"))) return null;
  if (options.backend === "auto" || options.backend === "florence2") {
    if (!hasManualMask && !targets.length && !visual.length) return null;
    if (targets.includes("re:") || visual.includes("re:")) return null;
  }
  return {
    ...options,
    ...(options.backend === "ocr" ? {} : { prompts: visual }),
    target_texts: targets,
    preserve_texts: splitList(preserve_texts),
  };
}
