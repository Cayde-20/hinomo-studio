import assert from "node:assert/strict";
import { test } from "node:test";
import { translations } from "../i18n.ts";
import {
  defaultEnabled, exportCodecs, isMacBackend, macEnabled, macExperimentHint, macSubtitles, macVideoError, needsMacH264,
} from "../platform.ts";
import type { EngineCatalogItem, FfmpegStatus } from "../types.ts";

const tools: FfmpegStatus = {
  available: true, source: "system_path", auto_install_supported: false,
  ffmpeg_path: "/opt/homebrew/bin/ffmpeg", ffprobe_path: "/opt/homebrew/bin/ffprobe",
  version: "9.1", video_backend: "video_toolbox", supported_codecs: ["hevc", "h264"],
};
const engine = { compute_backend: "apple_mps" } as EngineCatalogItem;

test("Apple Silicon starts with one stage even before FFmpeg is found", () => {
  assert.equal(isMacBackend([engine], null), true);
  assert.equal(isMacBackend([], { ...tools, available: false }), true);
  assert.equal(isMacBackend([], { ...tools, video_backend: "nvenc" }), false);
  assert.deepEqual(defaultEnabled, { watermark_removal: true, mosaic_restoration: false, upscaling: false });
  assert.deepEqual(macEnabled, { watermark_removal: false, mosaic_restoration: true, upscaling: false });
});

test("Mac exports require a successful hardware probe for each codec", () => {
  assert.deepEqual(exportCodecs(true, null), []);
  assert.deepEqual(exportCodecs(true, { ...tools, available: false }), []);
  assert.deepEqual(exportCodecs(true, { ...tools, video_backend: "nvenc" }), []);
  assert.deepEqual(exportCodecs(true, tools), ["h264", "hevc"]);
  assert.deepEqual(exportCodecs(true, { ...tools, supported_codecs: ["av1", "h264"] }), ["h264"]);
  assert.deepEqual(exportCodecs(true, { ...tools, supported_codecs: ["av1", "hevc"] }), ["hevc"]);
  const av1Only: FfmpegStatus = { ...tools, supported_codecs: ["av1"] };
  assert.deepEqual(exportCodecs(true, av1Only), []);
  assert.equal(macVideoError(av1Only, [engine], false), "macNoEncoder");
  for (const messages of Object.values(translations)) {
    assert.equal(/AV1/i.test(messages.macCodec), false);
  }
  assert.deepEqual(exportCodecs(false, null), ["hevc", "av1", "h264"]);
});

test("Japanese SRT output stays local and a standalone job can run without a video encoder", () => {
  assert.equal(macSubtitles().stt_engine_id, "stt-kotoba-whisper");
  for (const id of ["stt-kotoba-whisper", "stt-whisperx"] as const) {
    assert.deepEqual(macSubtitles(id), {
      stt_engine_id: id, source_language: "ja", target_language: "ja",
      local_only: true, write_srt: true, dual_subtitles: false, soft_mux: false, dry_run_stt: false,
      remote_profile_id: null, local_profile_id: null, local_required_vram_mb: 0,
      dictionary_name: null, approve_private_remote: false, approved_private_remote_origin: null,
      private_remote_approval_id: null,
    });
    assert.deepEqual(macSubtitles(id, true), { ...macSubtitles(id), soft_mux: true });
  }
  assert.equal(macVideoError(null, [engine], false, false), null);
  assert.equal(macVideoError(null, [{ ...engine, unavailable_reason: "metal_unavailable" }], false, false), "macMetalMissing");
  assert.equal(macVideoError(null, [engine], false, true), "macFfmpeg");
});

test("Missing resources, Metal, FFmpeg and internal H.264 support have distinct guidance", () => {
  assert.equal(macVideoError(tools, [engine, { ...engine, unavailable_reason: "missing_resources" }], false), "macResources");
  assert.equal(macVideoError(tools, [{ ...engine, unavailable_reason: "metal_unavailable" }], true), "macMetalMissing");
  assert.equal(macVideoError(null, [], false), "macFfmpeg");
  assert.equal(macVideoError({ ...tools, supported_codecs: [] }, [], false), "macNoEncoder");
  assert.equal(macVideoError({ ...tools, supported_codecs: ["hevc"] }, [engine], true), "macVideoMissing");
  assert.equal(macVideoError({ ...tools, supported_codecs: ["hevc"] }, [engine], false), null);
  assert.equal(macVideoError(tools, [engine], true), null);
});

test("Apple experiments use Mac guidance and a preinstalled LTX still needs enough memory", () => {
  const ltx = { ...engine, id: "mosaic-kukkiri-kiyo-ltx-v12", installed: true };
  const blocked = { ...ltx, installable: false, unavailable_reason: "insufficient_unified_memory" } as const;
  const diffu = { ...engine, id: "watermark-diffueraser" };
  assert.equal(macExperimentHint(ltx), "macLtxRequirements");
  assert.equal(macExperimentHint(diffu), "macDiffuWarning");
  assert.equal(macExperimentHint(blocked), "macLtxBlocked");
  assert.equal(macVideoError(tools, [blocked], true), "macLtxBlocked");
  assert.equal(macVideoError(tools, [ltx, diffu], true), null);
  assert.equal(needsMacH264(ltx.id), true);
  assert.equal(needsMacH264("mosaic-kukkiri-kiyo-v4"), true);
  assert.equal(needsMacH264("mosaic-lada-basicvsrpp"), false);
  assert.equal(needsMacH264(diffu.id), false);
  for (const item of [ltx, diffu]) assert.equal(macExperimentHint({ ...item, compute_backend: "cuda" }), null);
});
