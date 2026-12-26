import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
} from "react";
import { Badge } from "@astryxdesign/core/Badge";
import { Banner } from "@astryxdesign/core/Banner";
import { Button } from "@astryxdesign/core/Button";
import { Divider } from "@astryxdesign/core/Divider";
import { EmptyState } from "@astryxdesign/core/EmptyState";
import { useMediaQuery } from "@astryxdesign/core/hooks";
import { Icon } from "@astryxdesign/core/Icon";
import {
  HStack,
  Layout,
  LayoutContent,
  LayoutPanel,
  Stack,
  StackItem,
  VStack,
} from "@astryxdesign/core/Layout";
import { List, ListItem } from "@astryxdesign/core/List";
import { MetadataList, MetadataListItem } from "@astryxdesign/core/MetadataList";
import { NumberInput } from "@astryxdesign/core/NumberInput";
import { ProgressBar } from "@astryxdesign/core/ProgressBar";
import { ResizeHandle, useResizable } from "@astryxdesign/core/Resizable";
import {
  SegmentedControl,
  SegmentedControlItem,
} from "@astryxdesign/core/SegmentedControl";
import { Selector } from "@astryxdesign/core/Selector";
import { Slider } from "@astryxdesign/core/Slider";
import { Switch } from "@astryxdesign/core/Switch";
import { Tab, TabList } from "@astryxdesign/core/TabList";
import { Heading, Text } from "@astryxdesign/core/Text";
import { TextInput } from "@astryxdesign/core/TextInput";
import { useToast } from "@astryxdesign/core/Toast";
import { VisuallyHidden } from "@astryxdesign/core/VisuallyHidden";
import {
  ArrowDownIcon,
  ArrowPathIcon,
  ArrowUpIcon,
  CpuChipIcon,
  DocumentTextIcon,
  EyeIcon,
  FilmIcon,
  FolderOpenIcon,
  PlayIcon,
  ShieldCheckIcon,
  SparklesIcon,
  StopIcon,
  TrashIcon,
  WrenchScrewdriverIcon,
} from "@heroicons/react/24/outline";
import { MaskEditorCanvas, SplitCompareCanvas } from "../components/MediaCanvas";
import {
  cancelJob,
  detectHardwareTier,
  extractPreviewFrame,
  formatDurationMs,
  formatFps,
  isTauriRuntime,
  pickDirectory,
  pickVideoFile,
  probeMedia,
  resumeJob,
  runPreviewSample,
  stageLabel,
  submitJob,
} from "../lib/tauriBridge";
import type {
  EngineCatalogItem,
  HardwareTierInfo,
  JobSummary,
  LtxStagedMode,
  MediaInfo,
  MosaicEngineId,
  MosaicSensitivity,
  NormalizedMaskRegion,
  NvencCodec,
  PreviewSampleResponse,
  SeedVr2ColorCorrection,
  SeedVr2Precision,
  SttEngineId,
  SubtitleJobInput,
  TermDictionary,
  TranslationProfileView,
  TspanScale,
  UpscaleEngineId,
  VideoStage,
  VideoStageInput,
  WatermarkEngineId,
} from "../lib/types";

const styles: Record<string, CSSProperties> = {
  contentFill: {
    height: "100%",
  },
  besideEndHandle: {
    paddingInlineEnd: "var(--spacing-2)",
  },
  drawerContent: {
    minHeight: 0,
    overflow: "auto",
    paddingInline: "var(--spacing-4)",
    paddingBlock: "var(--spacing-3)",
  },
  tabListPadding: {
    paddingTop: "var(--spacing-2)",
    paddingInline: "var(--spacing-4)",
  },
  metadataCompact: {
    gap: "var(--spacing-1) var(--spacing-3)",
  },
  editorArea: {
    overflow: "auto",
    minHeight: 0,
    padding: "var(--spacing-4)",
  },
  panelScroll: {
    padding: "var(--spacing-4)",
    minWidth: 0,
    height: "100%",
    overflow: "auto",
  },
  propertiesPanel: {
    height: "100%",
    overflow: "auto",
  },
  propertiesContent: {
    flex: 1,
    minHeight: 0,
  },
  propertyActions: {
    marginTop: "auto",
  },
  drawerPanel: {
    flexShrink: 0,
    overflow: "hidden",
  },
};

const CODEC_OPTIONS = [
  { label: "NVENC H.265 / HEVC (Default)", value: "hevc" },
  { label: "NVENC AV1", value: "av1" },
  { label: "NVENC H.264 / AVC", value: "h264" },
];

const DEFAULT_STAGE_ORDER: VideoStage[] = [
  "watermark_removal",
  "mosaic_restoration",
  "upscaling",
];

const SENSITIVITY_OPTIONS = [
  { label: "High (Recommended)", value: "high" },
  { label: "Medium", value: "medium" },
  { label: "Low", value: "low" },
];

const SCALE_OPTIONS = [
  { label: "2x Upscale", value: "2" },
  { label: "4x Upscale", value: "4" },
];

const WATERMARK_ENGINE_OPTIONS = [
  { label: "LaMa", value: "watermark-lama" },
  { label: "DiffuEraser", value: "watermark-diffueraser" },
];

const MOSAIC_ENGINE_OPTIONS = [
  { label: "kukkiri kiyo-v4", value: "mosaic-kukkiri-kiyo-v4" },
  {
    label: "kukkiri kiyo-ltx-v1.2 (LTX-2.5)",
    value: "mosaic-kukkiri-kiyo-ltx-v12",
  },
];

const UPSCALE_ENGINE_OPTIONS = [
  { label: "TSPAN", value: "upscale-tspan" },
  { label: "SeedVR2 3B FP8", value: "upscale-seedvr2-3b" },
  { label: "SeedVR2 7B", value: "upscale-seedvr2-7b" },
];

const LTX_STAGED_MODE_OPTIONS = [
  { label: "Auto (VRAM/Resolution)", value: "auto" },
  { label: "Single Pass", value: "single" },
  { label: "Staged (Multi-pass)", value: "staged" },
];

const SEEDVR2_PRECISION_OPTIONS = [
  { label: "FP8 (Recommended)", value: "fp8" },
  { label: "BF16", value: "bf16" },
  { label: "FP16", value: "fp16" },
];

const SEEDVR2_COLOR_CORRECTION_OPTIONS = [
  { label: "LAB (Recommended)", value: "lab" },
  { label: "None", value: "none" },
];

const SEEDVR2_BATCH_SIZE_OPTIONS = [
  { label: "1 frame (4×0+1)", value: "1" },
  { label: "5 frames (4×1+1)", value: "5" },
  { label: "9 frames (4×2+1)", value: "9" },
  { label: "13 frames (4×3+1)", value: "13" },
  { label: "17 frames (4×4+1)", value: "17" },
];

const STT_ENGINE_OPTIONS = [
  { label: "Kotoba-Whisper (faster-whisper)", value: "stt-kotoba-whisper" },
  { label: "WhisperX (silero-vad default)", value: "stt-whisperx" },
];

const STAGE_TITLES: Record<VideoStage, string> = {
  watermark_removal: "Watermark Removal",
  mosaic_restoration: "Mosaic Restoration",
  upscaling: "Upscaling",
};

const ENGINE_LABELS: Record<string, string> = {
  "watermark-lama": "LaMa",
  "watermark-diffueraser": "DiffuEraser",
  "mosaic-kukkiri-kiyo-v4": "kukkiri kiyo-v4",
  "mosaic-kukkiri-kiyo-ltx-v12": "kukkiri kiyo-ltx-v1.2 (LTX-2.5)",
  "upscale-tspan": "TSPAN",
  "upscale-seedvr2-3b": "SeedVR2 3B FP8",
  "upscale-seedvr2-7b": "SeedVR2 7B",
};

function isValidFourNPlusOne(value: number): boolean {
  return Number.isInteger(value) && value >= 1 && (value - 1) % 4 === 0;
}

interface WorkbenchPageProps {
  engines: EngineCatalogItem[];
  jobs: JobSummary[];
  translationProfiles: TranslationProfileView[];
  termDictionaries: TermDictionary[];
  privateMode: boolean;
  activityLog: string[];
  onPrivateModeChange: (value: boolean) => void;
  onJobSubmitted: (job: JobSummary) => void;
  onJobResumed: (job: JobSummary) => void;
  onRefreshJobs: () => Promise<void>;
  onOpenEngineSettings: () => void;
  onAppendActivity: (message: string) => void;
}

function jobBadgeVariant(
  state: string
): "info" | "success" | "error" | "warning" | "neutral" {
  switch (state) {
    case "running":
      return "info";
    case "completed":
      return "success";
    case "failed":
      return "error";
    case "cancelled":
      return "warning";
    default:
      return "neutral";
  }
}

export default function WorkbenchPage({
  engines,
  jobs,
  translationProfiles,
  termDictionaries,
  privateMode,
  activityLog,
  onPrivateModeChange,
  onJobSubmitted,
  onJobResumed,
  onRefreshJobs,
  onOpenEngineSettings,
  onAppendActivity,
}: WorkbenchPageProps) {
  const showToast = useToast();
  const isMobile = useMediaQuery("(max-width: 768px)");

  const [sourcePath, setSourcePath] = useState("");
  const [outputDirectory, setOutputDirectory] = useState("");
  const [mediaInfo, setMediaInfo] = useState<MediaInfo | null>(null);
  const [frameDataUrl, setFrameDataUrl] = useState<string | null>(null);
  const [frameTimestampMs, setFrameTimestampMs] = useState(0);
  const [isProbing, setIsProbing] = useState(false);
  const [isExtractingFrame, setIsExtractingFrame] = useState(false);

  const [useClipRange, setUseClipRange] = useState(false);
  const [clipStartMs, setClipStartMs] = useState(0);
  const [clipEndMs, setClipEndMs] = useState(3000);

  const [hardwareTierInfo, setHardwareTierInfo] =
    useState<HardwareTierInfo | null>(null);
  const [stageOrder, setStageOrder] =
    useState<VideoStage[]>(DEFAULT_STAGE_ORDER);
  const [enabledStages, setEnabledStages] = useState<
    Record<VideoStage, boolean>
  >({
    watermark_removal: true,
    mosaic_restoration: false,
    upscaling: false,
  });

  const [watermarkEngineId, setWatermarkEngineId] =
    useState<WatermarkEngineId>("watermark-lama");
  const [maskRegions, setMaskRegions] = useState<NormalizedMaskRegion[]>([]);
  const [selectedRegionIndex, setSelectedRegionIndex] = useState<number | null>(
    null
  );
  const [cropPadding, setCropPadding] = useState(64);
  const [diffuChunkFrames, setDiffuChunkFrames] = useState(16);
  const [diffuMaxImgSize, setDiffuMaxImgSize] = useState(960);
  const [diffuInferenceSteps, setDiffuInferenceSteps] = useState(2);
  const [diffuModelPath, setDiffuModelPath] = useState("");
  const [dryRunInpaint, setDryRunInpaint] = useState(false);

  const [mosaicEngineId, setMosaicEngineId] = useState<MosaicEngineId>(
    "mosaic-kukkiri-kiyo-v4"
  );
  const [mosaicSensitivity, setMosaicSensitivity] =
    useState<MosaicSensitivity>("high");
  const [ltxStagedMode, setLtxStagedMode] = useState<LtxStagedMode>("auto");
  const [ltxStagedPasses, setLtxStagedPasses] = useState(3);
  const [mosaicSkipCheck, setMosaicSkipCheck] = useState(false);
  const [dryRunRestore, setDryRunRestore] = useState(false);

  const [upscaleEngineId, setUpscaleEngineId] =
    useState<UpscaleEngineId>("upscale-tspan");
  const [tspanScale, setTspanScale] = useState<TspanScale>(2);
  const [tspanTileSize, setTspanTileSize] = useState(512);
  const [tspanTileOverlap, setTspanTileOverlap] = useState(32);
  const [tspanModelPath, setTspanModelPath] = useState("");
  const [seedPrecision, setSeedPrecision] = useState<SeedVr2Precision>("fp8");
  const [seedColorCorrection, setSeedColorCorrection] =
    useState<SeedVr2ColorCorrection>("lab");
  const [seedEncodeTile, setSeedEncodeTile] = useState(512);
  const [seedDecodeTile, setSeedDecodeTile] = useState(512);
  const [seedVaeOverlap, setSeedVaeOverlap] = useState(64);
  const [seedBatchSize, setSeedBatchSize] = useState(5);
  const [seedBlocksToSwap, setSeedBlocksToSwap] = useState(0);
  const [seedModelPath, setSeedModelPath] = useState("");
  const [dryRunUpscale, setDryRunUpscale] = useState(false);

  const [subtitleEnabled, setSubtitleEnabled] = useState(false);
  const [sttEngineId, setSttEngineId] = useState<SttEngineId>(
    "stt-kotoba-whisper"
  );
  const [sourceLanguage, setSourceLanguage] = useState("ja");
  const [targetLanguage, setTargetLanguage] = useState("ko");
  const [dryRunStt, setDryRunStt] = useState(false);
  const [remoteProfileId, setRemoteProfileId] = useState("");
  const [localProfileId, setLocalProfileId] = useState("");
  const [localOnly, setLocalOnly] = useState(false);
  const [dictionaryName, setDictionaryName] = useState("");
  const [writeSrt, setWriteSrt] = useState(true);
  const [dualSubtitles, setDualSubtitles] = useState(false);
  const [softMux, setSoftMux] = useState(false);
  const [approvePrivateRemote, setApprovePrivateRemote] = useState(false);

  const [previewDurationSec, setPreviewDurationSec] = useState(2);
  const [previewResult, setPreviewResult] =
    useState<PreviewSampleResponse | null>(null);
  const [previewFrameIndex, setPreviewFrameIndex] = useState(0);
  const [splitPercent, setSplitPercent] = useState(50);
  const [isRunningPreview, setIsRunningPreview] = useState(false);

  const [codec, setCodec] = useState<NvencCodec>("hevc");
  const [isSubmittingJob, setIsSubmittingJob] = useState(false);
  const [resumingJobId, setResumingJobId] = useState<string | null>(null);

  const [centerMode, setCenterMode] = useState("mask");
  const [activeInspectorTab, setActiveInspectorTab] = useState("export");
  const [activeDrawerTab, setActiveDrawerTab] = useState("queue");

  const hasManualPresetEditsRef = useRef(false);

  const applySeedVr2Preset = useCallback(
    (
      info: HardwareTierInfo,
      engineId: "upscale-seedvr2-3b" | "upscale-seedvr2-7b",
      includeScale = false
    ) => {
      const preset = info.recommended_params[engineId];
      if (!preset) return;
      if (includeScale && (preset.scale === 2 || preset.scale === 4)) {
        setTspanScale(preset.scale);
      }
      if (
        preset.precision === "fp8" ||
        preset.precision === "bf16" ||
        preset.precision === "fp16"
      ) {
        setSeedPrecision(preset.precision);
      }
      if (
        preset.color_correction === "lab" ||
        preset.color_correction === "none"
      ) {
        setSeedColorCorrection(preset.color_correction);
      }
      if (typeof preset.vae_encode_tile_size === "number") {
        setSeedEncodeTile(preset.vae_encode_tile_size);
      }
      if (typeof preset.vae_decode_tile_size === "number") {
        setSeedDecodeTile(preset.vae_decode_tile_size);
      }
      if (typeof preset.vae_overlap === "number") {
        setSeedVaeOverlap(preset.vae_overlap);
      }
      if (
        typeof preset.batch_size === "number" &&
        isValidFourNPlusOne(preset.batch_size)
      ) {
        setSeedBatchSize(preset.batch_size);
      }
      if (typeof preset.blocks_to_swap === "number") {
        setSeedBlocksToSwap(preset.blocks_to_swap);
      }
    },
    []
  );

  const applyTierPresetsWithEngines = useCallback(
    (
      info: HardwareTierInfo,
      enginesSelection: {
        watermark: WatermarkEngineId;
        mosaic: MosaicEngineId;
        upscale: UpscaleEngineId;
      }
    ) => {
      const lamaPreset = info.recommended_params["watermark-lama"];
      const diffuPreset = info.recommended_params["watermark-diffueraser"];
      if (
        enginesSelection.watermark === "watermark-diffueraser" &&
        diffuPreset &&
        typeof diffuPreset.crop_padding === "number"
      ) {
        setCropPadding(diffuPreset.crop_padding);
      } else if (lamaPreset && typeof lamaPreset.crop_padding === "number") {
        setCropPadding(lamaPreset.crop_padding);
      }
      if (diffuPreset) {
        if (typeof diffuPreset.chunk_frames === "number") {
          setDiffuChunkFrames(diffuPreset.chunk_frames);
        }
        if (typeof diffuPreset.max_img_size === "number") {
          setDiffuMaxImgSize(diffuPreset.max_img_size);
        }
        if (typeof diffuPreset.num_inference_steps === "number") {
          setDiffuInferenceSteps(diffuPreset.num_inference_steps);
        }
      }

      const kukkiriPreset = info.recommended_params["mosaic-kukkiri-kiyo-v4"];
      const ltxPreset = info.recommended_params["mosaic-kukkiri-kiyo-ltx-v12"];
      const activeMosaicPreset =
        enginesSelection.mosaic === "mosaic-kukkiri-kiyo-ltx-v12"
          ? ltxPreset
          : kukkiriPreset;
      if (
        activeMosaicPreset &&
        (activeMosaicPreset.sensitivity === "low" ||
          activeMosaicPreset.sensitivity === "medium" ||
          activeMosaicPreset.sensitivity === "high")
      ) {
        setMosaicSensitivity(activeMosaicPreset.sensitivity);
      }
      if (ltxPreset) {
        if (
          ltxPreset.staged_mode === "auto" ||
          ltxPreset.staged_mode === "single" ||
          ltxPreset.staged_mode === "staged"
        ) {
          setLtxStagedMode(ltxPreset.staged_mode);
        }
        if (typeof ltxPreset.staged_passes === "number") {
          setLtxStagedPasses(ltxPreset.staged_passes);
        }
      }

      const tspanPreset = info.recommended_params["upscale-tspan"];
      if (tspanPreset) {
        if (tspanPreset.scale === 2 || tspanPreset.scale === 4) {
          setTspanScale(tspanPreset.scale);
        }
        if (typeof tspanPreset.tile_size === "number") {
          setTspanTileSize(tspanPreset.tile_size);
        }
        if (typeof tspanPreset.tile_overlap === "number") {
          setTspanTileOverlap(tspanPreset.tile_overlap);
        }
      }

      if (
        enginesSelection.upscale === "upscale-seedvr2-3b" ||
        enginesSelection.upscale === "upscale-seedvr2-7b"
      ) {
        applySeedVr2Preset(info, enginesSelection.upscale, true);
      } else {
        applySeedVr2Preset(info, "upscale-seedvr2-3b", true);
      }
    },
    [applySeedVr2Preset]
  );

  const applyTierPresetsFromInfo = useCallback(
    (info: HardwareTierInfo) => {
      applyTierPresetsWithEngines(info, {
        watermark: watermarkEngineId,
        mosaic: mosaicEngineId,
        upscale: upscaleEngineId,
      });
    },
    [
      applyTierPresetsWithEngines,
      mosaicEngineId,
      upscaleEngineId,
      watermarkEngineId,
    ]
  );

  const selectedEngineIdForStage = useCallback(
    (stage: VideoStage): string => {
      switch (stage) {
        case "watermark_removal":
          return watermarkEngineId;
        case "mosaic_restoration":
          return mosaicEngineId;
        case "upscaling":
          return upscaleEngineId;
      }
    },
    [mosaicEngineId, upscaleEngineId, watermarkEngineId]
  );

  // Detect once on mount so switching stage engines does not re-query GPU telemetry.
  useEffect(() => {
    let active = true;
    void detectHardwareTier()
      .then((info) => {
        if (!active) return;
        setHardwareTierInfo(info);
        if (!hasManualPresetEditsRef.current) {
          applyTierPresetsWithEngines(info, {
            watermark: "watermark-lama",
            mosaic: "mosaic-kukkiri-kiyo-v4",
            upscale: "upscale-tspan",
          });
        }
      })
      .catch(() => {
        // Fallback already handled inside bridge/backend.
      });
    return () => {
      active = false;
    };
  }, [applyTierPresetsWithEngines]);

  const startPanel = useResizable({
    defaultSize: 300,
    minSize: 220,
    maxSize: 440,
    collapsible: true,
    collapsedSize: 50,
  });

  const endPanel = useResizable({
    defaultSize: 340,
    minSize: 240,
    maxSize: 500,
    collapsible: true,
    collapsedSize: 50,
  });

  const bottomPanel = useResizable({
    defaultSize: 240,
    minSize: 96,
    maxSize: 520,
    direction: "vertical",
    collapsible: true,
    collapsedSize: 44,
  });

  const enginesById = useMemo(() => {
    const map = new Map<string, EngineCatalogItem>();
    for (const engine of engines) {
      map.set(engine.id, engine);
    }
    return map;
  }, [engines]);

  const activeStageOrder = useMemo(
    () => stageOrder.filter((stage) => enabledStages[stage]),
    [stageOrder, enabledStages]
  );

  const remoteProfileOptions = useMemo(
    () => [
      { label: "None (disabled)", value: "" },
      ...translationProfiles
        .filter((profile) => !profile.is_local)
        .map((profile) => ({
          label: `${profile.name} (${profile.model})`,
          value: profile.id,
        })),
    ],
    [translationProfiles]
  );

  const localProfileOptions = useMemo(
    () => [
      { label: "None (disabled)", value: "" },
      ...translationProfiles
        .filter((profile) => profile.is_local)
        .map((profile) => ({
          label: `${profile.name} (${profile.model})`,
          value: profile.id,
        })),
    ],
    [translationProfiles]
  );

  const dictionaryOptions = useMemo(
    () => [
      { label: "None", value: "" },
      ...termDictionaries.map((dict) => ({
        label: `${dict.name} (${dict.entries.length})`,
        value: dict.name,
      })),
    ],
    [termDictionaries]
  );

  useEffect(() => {
    if (!privateMode && approvePrivateRemote) {
      setApprovePrivateRemote(false);
    }
  }, [privateMode, approvePrivateRemote]);

  const missingActiveEngines = useMemo(
    () => {
      const ids = activeStageOrder.map((stage) =>
        selectedEngineIdForStage(stage)
      );
      if (subtitleEnabled) {
        ids.push(sttEngineId);
      }
      return ids
        .map((id) => enginesById.get(id))
        .filter((engine): engine is EngineCatalogItem =>
          Boolean(engine && !engine.installed)
        );
    },
    [
      activeStageOrder,
      enginesById,
      selectedEngineIdForStage,
      sttEngineId,
      subtitleEnabled,
    ]
  );

  const hasRunningJob = useMemo(
    () => jobs.some((job) => job.state === "running"),
    [jobs]
  );

  const handleApplyTierPresets = () => {
    if (!hardwareTierInfo) return;
    applyTierPresetsFromInfo(hardwareTierInfo);
    hasManualPresetEditsRef.current = false;
    onAppendActivity(
      `Applied Hardware Tier (${hardwareTierInfo.tier_label}) recommended VRAM presets`
    );
    showToast({
      body: `Applied ${hardwareTierInfo.tier_label} tier presets across all 7 video Engines.`,
      uniqueID: "tier-presets-applied",
    });
  };

  const handleToggleStage = (stage: VideoStage, enabled: boolean) => {
    if (
      !enabled &&
      !subtitleEnabled &&
      activeStageOrder.length <= 1 &&
      enabledStages[stage]
    ) {
      showToast({
        body: "At least one video Stage or Subtitle pipeline must remain enabled.",
        type: "error",
        uniqueID: "stage-min-one",
      });
      return;
    }
    setEnabledStages((prev) => ({ ...prev, [stage]: enabled }));
  };

  const handleMoveStage = (index: number, delta: -1 | 1) => {
    const target = index + delta;
    if (target < 0 || target >= stageOrder.length) return;
    setStageOrder((prev) => {
      const next = [...prev];
      const [moved] = next.splice(index, 1);
      next.splice(target, 0, moved);
      return next;
    });
  };

  const handleRestoreDefaultOrder = () => {
    setStageOrder(DEFAULT_STAGE_ORDER);
    onAppendActivity(
      "Restored default Stage Order (Watermark Removal -> Mosaic Restoration -> Upscaling)"
    );
  };

  const durationMs = mediaInfo
    ? Math.max(1000, Math.round(mediaInfo.duration_seconds * 1000))
    : 10000;

  const completedOutputs = useMemo(
    () =>
      jobs.flatMap((job) =>
        job.outputs.map((artifact) => ({
          jobId: job.id,
          privateMode: job.private_mode,
          artifact,
        }))
      ),
    [jobs]
  );

  const handleBrowseSource = async () => {
    const picked = await pickVideoFile();
    if (!picked) {
      if (!isTauriRuntime()) {
        showToast({
          body: "File picker requires the Tauri desktop app. You can still type a path directly.",
          uniqueID: "source-picker-fallback",
        });
      }
      return;
    }
    setSourcePath(picked);
    await handleProbe(picked);
  };

  const handleBrowseOutputDir = async () => {
    const picked = await pickDirectory("Select Output Artifact Folder");
    if (!picked) {
      if (!isTauriRuntime()) {
        showToast({
          body: "Folder picker requires the Tauri desktop app. Type an output folder path directly.",
          uniqueID: "output-picker-fallback",
        });
      }
      return;
    }
    setOutputDirectory(picked);
  };

  const handleProbe = async (targetPath?: string) => {
    const path = (targetPath ?? sourcePath).trim();
    if (!path) {
      showToast({
        body: "Enter or select a Source Media file first.",
        type: "error",
        uniqueID: "probe-empty",
      });
      return;
    }
    setIsProbing(true);
    try {
      const probed = await probeMedia(path);
      setMediaInfo(probed.media_info);
      setFrameDataUrl(probed.preview_frame_data_url);
      setFrameTimestampMs(probed.preview_timestamp_ms);
      const totalMs = Math.max(
        1000,
        Math.round(probed.media_info.duration_seconds * 1000)
      );
      setClipStartMs(0);
      setClipEndMs(totalMs);
      setPreviewResult(null);
      setCenterMode("mask");
      onAppendActivity(
        privateMode
          ? "Probed Source Media in Private Mode (no thumbnail cached on disk)"
          : `Probed Source Media (${probed.media_info.width}x${probed.media_info.height}, ${formatFps(probed.media_info.frame_rate)})`
      );
    } catch (error) {
      showToast({
        body: error instanceof Error ? error.message : String(error),
        type: "error",
        uniqueID: "probe-error",
      });
    } finally {
      setIsProbing(false);
    }
  };

  const handleExtractFrame = async (timestampMs: number) => {
    const path = sourcePath.trim();
    if (!path) return;
    setIsExtractingFrame(true);
    try {
      const frame = await extractPreviewFrame(path, timestampMs);
      setFrameDataUrl(frame.data_url);
      setFrameTimestampMs(frame.timestamp_ms);
    } catch (error) {
      showToast({
        body: error instanceof Error ? error.message : String(error),
        type: "error",
        uniqueID: "frame-extract-error",
      });
    } finally {
      setIsExtractingFrame(false);
    }
  };

  const handleAddMaskRegion = (region: NormalizedMaskRegion) => {
    setMaskRegions((prev) => {
      const next = [...prev, region];
      setSelectedRegionIndex(next.length - 1);
      return next;
    });
  };

  const handleRemoveMaskRegion = (index: number) => {
    setMaskRegions((prev) => prev.filter((_, idx) => idx !== index));
    setSelectedRegionIndex((prev) =>
      prev === index ? null : prev !== null && prev > index ? prev - 1 : prev
    );
  };

  const handleRunPreviewSample = async () => {
    if (isRunningPreview) return;
    if (hasRunningJob) {
      showToast({
        body: "A GPU Job is currently running. Preview Sample shares the single GPU queue and can start after it finishes.",
        uniqueID: "preview-gpu-busy",
      });
      return;
    }
    if (!sourcePath.trim()) {
      showToast({
        body: "Select and probe a Source Media file before running Preview Sample.",
        type: "error",
        uniqueID: "preview-no-source",
      });
      return;
    }
    if (maskRegions.length === 0) {
      showToast({
        body: "Draw at least one Mask Region on the frame before running Preview Sample.",
        type: "error",
        uniqueID: "preview-no-mask",
      });
      return;
    }
    const desiredDurationMs = Math.min(
      5000,
      Math.max(1000, Math.round(previewDurationSec * 1000))
    );
    const startMs = useClipRange ? clipStartMs : frameTimestampMs;
    const maxStart = Math.max(0, durationMs - desiredDurationMs);
    const clampedStart = Math.min(startMs, maxStart);
    const endMs = clampedStart + desiredDurationMs;

    setIsRunningPreview(true);
    try {
      const result = await runPreviewSample({
        source_path: sourcePath.trim(),
        start_ms: clampedStart,
        end_ms: endMs,
        mask_regions: maskRegions,
        crop_padding: cropPadding,
        dry_run_inpaint: false,
        private_mode: privateMode,
        frame_samples: 3,
      });
      setPreviewResult(result);
      setPreviewFrameIndex(0);
      setSplitPercent(50);
      setCenterMode("compare");
      onAppendActivity(
        `Preview Sample ready (${formatDurationMs(result.start_ms)} - ${formatDurationMs(result.end_ms)}, ${result.frames.length} comparison frames; ephemeral workspace cleaned)`
      );
    } catch (error) {
      showToast({
        body: error instanceof Error ? error.message : String(error),
        type: "error",
        uniqueID: "preview-run-error",
      });
    } finally {
      setIsRunningPreview(false);
    }
  };

  const handleSubmitJob = async () => {
    if (!sourcePath.trim() || !outputDirectory.trim()) {
      showToast({
        body: "Both Source Media and Output Folder are required to submit a Job.",
        type: "error",
        uniqueID: "job-missing-paths",
      });
      return;
    }
    if (activeStageOrder.length === 0 && !subtitleEnabled) {
      showToast({
        body: "Enable at least one video Stage or the Subtitle pipeline before submitting a Job.",
        type: "error",
        uniqueID: "job-no-stages",
      });
      return;
    }
    if (enabledStages.watermark_removal && maskRegions.length === 0) {
      showToast({
        body: "Add at least one Mask Region while Watermark Removal is enabled.",
        type: "error",
        uniqueID: "job-missing-mask",
      });
      return;
    }
    if (
      subtitleEnabled &&
      (!sourceLanguage.trim() || !targetLanguage.trim())
    ) {
      showToast({
        body: "Source and target languages are required when Subtitles are enabled.",
        type: "error",
        uniqueID: "job-missing-lang",
      });
      return;
    }
    if (
      enabledStages.watermark_removal &&
      watermarkEngineId === "watermark-diffueraser" &&
      (diffuChunkFrames < 1 ||
        diffuChunkFrames > 64 ||
        diffuMaxImgSize < 256 ||
        diffuMaxImgSize > 4096 ||
        diffuInferenceSteps < 1 ||
        diffuInferenceSteps > 50)
    ) {
      showToast({
        body: "DiffuEraser requires chunk_frames 1..64, max_img_size 256..4096, and inference steps 1..50.",
        type: "error",
        uniqueID: "job-invalid-diffueraser",
      });
      return;
    }
    if (
      enabledStages.mosaic_restoration &&
      mosaicEngineId === "mosaic-kukkiri-kiyo-ltx-v12" &&
      (ltxStagedPasses < 1 || ltxStagedPasses > 8)
    ) {
      showToast({
        body: "kukkiri kiyo-ltx-v1.2 staged_passes must be between 1 and 8.",
        type: "error",
        uniqueID: "job-invalid-ltx",
      });
      return;
    }
    if (
      enabledStages.upscaling &&
      upscaleEngineId === "upscale-tspan" &&
      (tspanTileSize < 64 ||
        tspanTileSize > 2048 ||
        tspanTileOverlap < 0 ||
        tspanTileOverlap * 2 >= tspanTileSize)
    ) {
      showToast({
        body: "TSPAN tile_size must be 64..2048 and tile_overlap must be less than tile_size / 2.",
        type: "error",
        uniqueID: "job-invalid-tspan",
      });
      return;
    }
    if (
      enabledStages.upscaling &&
      (upscaleEngineId === "upscale-seedvr2-3b" ||
        upscaleEngineId === "upscale-seedvr2-7b")
    ) {
      const minTile = Math.min(seedEncodeTile, seedDecodeTile);
      if (
        seedEncodeTile < 128 ||
        seedDecodeTile < 128 ||
        seedVaeOverlap < 0 ||
        seedVaeOverlap * 2 >= minTile
      ) {
        showToast({
          body: "SeedVR2 VAE tile sizes must be >= 128 and vae_overlap must be less than min(encode, decode) / 2.",
          type: "error",
          uniqueID: "job-invalid-seedvr2-tile",
        });
        return;
      }
      if (!isValidFourNPlusOne(seedBatchSize)) {
        showToast({
          body: "SeedVR2 batch_size must satisfy 4n+1 (1, 5, 9, 13, 17, ...).",
          type: "error",
          uniqueID: "job-invalid-seedvr2-batch",
        });
        return;
      }
    }
    if (useClipRange && clipEndMs <= clipStartMs) {
      showToast({
        body: "Clip Range end must be greater than start.",
        type: "error",
        uniqueID: "job-invalid-range",
      });
      return;
    }

    const stages: VideoStageInput[] = activeStageOrder.map((stage) => {
      switch (stage) {
        case "watermark_removal":
          if (watermarkEngineId === "watermark-diffueraser") {
            return {
              stage: "watermark_removal",
              engine_id: "watermark-diffueraser",
              mask_regions: maskRegions,
              crop_padding: cropPadding,
              chunk_frames: diffuChunkFrames,
              max_img_size: diffuMaxImgSize,
              num_inference_steps: diffuInferenceSteps,
              model_path: diffuModelPath.trim() ? diffuModelPath.trim() : null,
              dry_run_inpaint: dryRunInpaint,
            };
          }
          return {
            stage: "watermark_removal",
            engine_id: "watermark-lama",
            mask_regions: maskRegions,
            crop_padding: cropPadding,
            dry_run_inpaint: dryRunInpaint,
          };
        case "mosaic_restoration":
          if (mosaicEngineId === "mosaic-kukkiri-kiyo-ltx-v12") {
            return {
              stage: "mosaic_restoration",
              engine_id: "mosaic-kukkiri-kiyo-ltx-v12",
              model: "kiyo-ltx-v1.2",
              sensitivity: mosaicSensitivity,
              staged_mode: ltxStagedMode,
              staged_passes: ltxStagedPasses,
              min_free_vram_mb: 7680,
              skip_check: mosaicSkipCheck,
              dry_run_restore: dryRunRestore,
            };
          }
          return {
            stage: "mosaic_restoration",
            engine_id: "mosaic-kukkiri-kiyo-v4",
            model: "kiyo-v4",
            sensitivity: mosaicSensitivity,
            skip_check: mosaicSkipCheck,
            dry_run_restore: dryRunRestore,
          };
        case "upscaling":
          if (
            upscaleEngineId === "upscale-seedvr2-3b" ||
            upscaleEngineId === "upscale-seedvr2-7b"
          ) {
            return {
              stage: "upscaling",
              engine_id: upscaleEngineId,
              scale: tspanScale,
              precision: seedPrecision,
              attention: "sdpa",
              color_correction: seedColorCorrection,
              vae_encode_tile_size: seedEncodeTile,
              vae_decode_tile_size: seedDecodeTile,
              vae_overlap: seedVaeOverlap,
              batch_size: seedBatchSize,
              blocks_to_swap: seedBlocksToSwap,
              model_path: seedModelPath.trim() ? seedModelPath.trim() : null,
              dry_run_upscale: dryRunUpscale,
            };
          }
          return {
            stage: "upscaling",
            engine_id: "upscale-tspan",
            scale: tspanScale,
            tile_size: tspanTileSize,
            tile_overlap: tspanTileOverlap,
            model_path: tspanModelPath.trim() ? tspanModelPath.trim() : null,
            dry_run_upscale: dryRunUpscale,
          };
      }
    });

    const subtitlePayload: SubtitleJobInput | null = subtitleEnabled
      ? {
          stt_engine_id: sttEngineId,
          source_language: sourceLanguage.trim(),
          target_language: targetLanguage.trim(),
          dry_run_stt: dryRunStt,
          remote_profile_id: remoteProfileId || null,
          local_profile_id: localProfileId || null,
          local_only: localOnly,
          local_required_vram_mb: 2048,
          dictionary_name: dictionaryName || null,
          write_srt: writeSrt,
          dual_subtitles: dualSubtitles,
          soft_mux: softMux && activeStageOrder.length > 0,
          approve_private_remote:
            privateMode && Boolean(remoteProfileId) && approvePrivateRemote,
        }
      : null;

    setIsSubmittingJob(true);
    try {
      const summary = await submitJob({
        source_path: sourcePath.trim(),
        output_directory: outputDirectory.trim(),
        clip_range: useClipRange
          ? { start_ms: clipStartMs, end_ms: clipEndMs }
          : null,
        stages,
        hardware_tier: hardwareTierInfo?.tier ?? null,
        mask_regions: enabledStages.watermark_removal ? maskRegions : [],
        crop_padding: cropPadding,
        codec,
        private_mode: privateMode,
        dry_run_inpaint: dryRunInpaint,
        subtitle: subtitlePayload,
      });
      setApprovePrivateRemote(false);
      onJobSubmitted(summary);
      setActiveDrawerTab("queue");
      const summaryPipeline = [
        ...activeStageOrder.map(stageLabel),
        ...(subtitleEnabled ? [sttEngineId] : []),
      ].join(" -> ");
      showToast({
        body: privateMode
          ? `Job ${summary.id} started in Private Mode (no SQLite history)`
          : `Job ${summary.id} queued (${summaryPipeline})`,
        uniqueID: `job-start-${summary.id}`,
      });
    } catch (error) {
      showToast({
        body: error instanceof Error ? error.message : String(error),
        type: "error",
        uniqueID: "job-submit-error",
      });
    } finally {
      setIsSubmittingJob(false);
    }
  };

  const handleResumeJob = async (jobId: string) => {
    if (resumingJobId !== null) return;
    setResumingJobId(jobId);
    try {
      const resumed = await resumeJob(jobId);
      onJobResumed(resumed);
      setActiveDrawerTab("queue");
      showToast({
        body: `Resumed Job ${resumed.id} skipping ${resumed.completed_stages.length} completed stage(s).`,
        uniqueID: `job-resume-${resumed.id}`,
      });
    } catch (error) {
      showToast({
        body: error instanceof Error ? error.message : String(error),
        type: "error",
        uniqueID: `job-resume-err-${jobId}`,
      });
    } finally {
      setResumingJobId(null);
    }
  };

  const handleCancelJob = async (jobId: string) => {
    try {
      await cancelJob(jobId);
      onAppendActivity(`Cancellation requested for ${jobId}`);
    } catch (error) {
      showToast({
        body: error instanceof Error ? error.message : String(error),
        type: "error",
        uniqueID: `job-cancel-${jobId}`,
      });
    }
  };

  return (
    <Layout
      height="fill"
      content={
        <LayoutContent role="main" padding={0}>
          <VisuallyHidden as="h1">Hinomo Studio Workbench</VisuallyHidden>
          <Layout
            height="fill"
            start={
              isMobile ? undefined : (
                <>
                  {!startPanel.isCollapsed && (
                    <LayoutPanel
                      width={startPanel.size}
                      hasDivider={false}
                      padding={0}
                    >
                      <VStack gap={4} style={styles.panelScroll}>
                        <VStack gap={2}>
                          <Heading level={3} accessibilityLevel={2}>
                            Source Media
                          </Heading>
                          <TextInput
                            label="Source Media file"
                            value={sourcePath}
                            onChange={setSourcePath}
                            placeholder="Path to immutable source video"
                            size="sm"
                          />
                          <HStack gap={2}>
                            <Button
                              label="Browse"
                              size="sm"
                              variant="secondary"
                              icon={<Icon icon={FolderOpenIcon} size="xsm" />}
                              onClick={handleBrowseSource}
                            />
                            <Button
                              label="Probe"
                              size="sm"
                              variant="primary"
                              isLoading={isProbing}
                              onClick={() => handleProbe()}
                            />
                          </HStack>
                        </VStack>

                        {mediaInfo && (
                          <>
                            <Divider />
                            <VStack gap={2}>
                              <Heading level={4} accessibilityLevel={3}>
                                Media Info
                              </Heading>
                              <MetadataList style={styles.metadataCompact}>
                                <MetadataListItem label="Resolution">
                                  {mediaInfo.width} x {mediaInfo.height}
                                </MetadataListItem>
                                <MetadataListItem label="Frame rate">
                                  {formatFps(mediaInfo.frame_rate)}
                                </MetadataListItem>
                                <MetadataListItem label="Duration">
                                  {formatDurationMs(
                                    mediaInfo.duration_seconds * 1000
                                  )}
                                </MetadataListItem>
                                <MetadataListItem label="Video">
                                  {mediaInfo.video_codec}
                                </MetadataListItem>
                                <MetadataListItem label="Audio">
                                  {mediaInfo.audio_codecs.length > 0
                                    ? `${mediaInfo.audio_codecs.join(", ")} (passthrough)`
                                    : "None"}
                                </MetadataListItem>
                              </MetadataList>
                            </VStack>
                          </>
                        )}

                        <Divider />

                        <VStack gap={2}>
                          <Heading level={4} accessibilityLevel={3}>
                            Clip Range
                          </Heading>
                          <Switch
                            label="Process custom Clip Range"
                            value={useClipRange}
                            onChange={setUseClipRange}
                            labelPosition="start"
                            labelSpacing="spread"
                          />
                          {useClipRange && (
                            <VStack gap={2}>
                              <NumberInput
                                label="Start"
                                value={clipStartMs}
                                onChange={setClipStartMs}
                                min={0}
                                max={durationMs}
                                step={250}
                                units="ms"
                                size="sm"
                                isIntegerOnly
                              />
                              <NumberInput
                                label="End"
                                value={clipEndMs}
                                onChange={setClipEndMs}
                                min={0}
                                max={durationMs}
                                step={250}
                                units="ms"
                                size="sm"
                                isIntegerOnly
                              />
                            </VStack>
                          )}
                        </VStack>

                        <Divider />

                        <VStack gap={2}>
                          <HStack hAlign="between" vAlign="center">
                            <Heading level={4} accessibilityLevel={3}>
                              Mask Regions
                            </Heading>
                            <Badge label={String(maskRegions.length)} />
                          </HStack>
                          <NumberInput
                            label="Crop padding"
                            value={cropPadding}
                            onChange={(val) => {
                              hasManualPresetEditsRef.current = true;
                              setCropPadding(val);
                            }}
                            min={0}
                            max={256}
                            step={8}
                            units="px"
                            size="sm"
                            isIntegerOnly
                          />
                          {maskRegions.length === 0 ? (
                            <Text type="supporting" color="secondary">
                              Drag on the frame to add normalized [x, y, w, h]
                              Mask Regions.
                            </Text>
                          ) : (
                            <VStack gap={1}>
                              <List density="compact">
                                {maskRegions.map(([x, y, w, h], index) => (
                                  <ListItem
                                    key={`${index}-${x}-${y}-${w}-${h}`}
                                    label={`Region ${index + 1}`}
                                    description={`[${x.toFixed(2)}, ${y.toFixed(2)}, ${w.toFixed(2)}, ${h.toFixed(2)}]`}
                                    isSelected={selectedRegionIndex === index}
                                    onClick={() =>
                                      setSelectedRegionIndex(index)
                                    }
                                    endContent={
                                      <Button
                                        label={`Remove region ${index + 1}`}
                                        variant="ghost"
                                        size="sm"
                                        isIconOnly
                                        icon={
                                          <Icon icon={TrashIcon} size="xsm" />
                                        }
                                        onClick={(e) => {
                                          e.stopPropagation();
                                          handleRemoveMaskRegion(index);
                                        }}
                                      />
                                    }
                                  />
                                ))}
                              </List>
                              <Button
                                label="Clear all regions"
                                size="sm"
                                variant="ghost"
                                onClick={() => {
                                  setMaskRegions([]);
                                  setSelectedRegionIndex(null);
                                }}
                              />
                            </VStack>
                          )}
                        </VStack>
                      </VStack>
                    </LayoutPanel>
                  )}
                  <ResizeHandle
                    direction="horizontal"
                    hasDivider
                    isAlwaysVisible={false}
                    resizable={startPanel.props}
                    label="Resize Source and Mask panel"
                  />
                </>
              )
            }
            content={
              <LayoutContent padding={0}>
                <Layout
                  height="fill"
                  content={
                    <LayoutContent padding={0}>
                      <Stack direction="vertical" style={styles.contentFill}>
                        <StackItem
                          size="fill"
                          style={
                            isMobile
                              ? styles.editorArea
                              : {
                                  ...styles.editorArea,
                                  ...styles.besideEndHandle,
                                }
                          }
                        >
                          <VStack gap={4}>
                            <HStack hAlign="between" vAlign="center" gap={3}>
                              <SegmentedControl
                                label="Viewport mode"
                                value={centerMode}
                                onChange={setCenterMode}
                                size="sm"
                              >
                                <SegmentedControlItem
                                  label="Mask Editor"
                                  value="mask"
                                />
                                <SegmentedControlItem
                                  label="Split Compare"
                                  value="compare"
                                />
                              </SegmentedControl>
                              <HStack gap={2} vAlign="center">
                                <NumberInput
                                  label="Preview length"
                                  isLabelHidden
                                  value={previewDurationSec}
                                  onChange={(val) =>
                                    setPreviewDurationSec(
                                      Math.min(5, Math.max(1, val))
                                    )
                                  }
                                  min={1}
                                  max={5}
                                  step={1}
                                  units="s"
                                  size="sm"
                                  isIntegerOnly
                                />
                                <Button
                                  label="Preview Sample (1-5s)"
                                  size="sm"
                                  variant="secondary"
                                  icon={<Icon icon={EyeIcon} size="xsm" />}
                                  isLoading={isRunningPreview}
                                  isDisabled={isRunningPreview || hasRunningJob}
                                  tooltip={
                                    hasRunningJob
                                      ? "Wait for the active GPU Job to finish before running Preview Sample"
                                      : undefined
                                  }
                                  onClick={handleRunPreviewSample}
                                />
                              </HStack>
                            </HStack>

                            {privateMode && (
                              <Banner
                                status="info"
                                title="Private Mode active"
                                description="Frames, Preview Samples, and Job state remain in memory or ephemeral random directories and leave 0 SQLite records."
                              />
                            )}

                            {centerMode === "mask" ? (
                              <VStack gap={3}>
                                <MaskEditorCanvas
                                  frameDataUrl={frameDataUrl}
                                  maskRegions={maskRegions}
                                  selectedRegionIndex={selectedRegionIndex}
                                  onAddRegion={handleAddMaskRegion}
                                  onSelectRegion={setSelectedRegionIndex}
                                />
                                {mediaInfo && (
                                  <HStack gap={3} vAlign="end">
                                    <StackItem size="fill">
                                      <Slider
                                        label="Frame inspection timestamp"
                                        value={frameTimestampMs}
                                        min={0}
                                        max={Math.max(1, durationMs - 100)}
                                        step={100}
                                        valueDisplay="text"
                                        formatValue={(val) =>
                                          formatDurationMs(val)
                                        }
                                        onChange={(
                                          val: number | [number, number]
                                        ) => {
                                          if (typeof val === "number") {
                                            setFrameTimestampMs(val);
                                          }
                                        }}
                                      />
                                    </StackItem>
                                    <Button
                                      label="Extract Frame"
                                      size="sm"
                                      variant="secondary"
                                      isLoading={isExtractingFrame}
                                      onClick={() =>
                                        handleExtractFrame(frameTimestampMs)
                                      }
                                    />
                                  </HStack>
                                )}
                              </VStack>
                            ) : (
                              <SplitCompareCanvas
                                frames={previewResult?.frames ?? []}
                                frameIndex={previewFrameIndex}
                                splitPercent={splitPercent}
                                onFrameIndexChange={setPreviewFrameIndex}
                                onSplitPercentChange={setSplitPercent}
                              />
                            )}
                          </VStack>
                        </StackItem>

                        <ResizeHandle
                          direction="vertical"
                          hasDivider
                          isReversed
                          isAlwaysVisible={false}
                          resizable={bottomPanel.props}
                          label="Resize Job Queue drawer"
                        />

                        {!bottomPanel.isCollapsed && (
                          <Stack
                            direction="vertical"
                            height={bottomPanel.size}
                            style={styles.drawerPanel}
                          >
                            <HStack
                              hAlign="between"
                              vAlign="center"
                              style={styles.tabListPadding}
                            >
                              <TabList
                                value={activeDrawerTab}
                                onChange={setActiveDrawerTab}
                                size="sm"
                                hasDivider={false}
                              >
                                <Tab label="Job Queue" value="queue" />
                                <Tab label="Output Artifacts" value="outputs" />
                                <Tab label="Activity" value="activity" />
                              </TabList>
                              <Button
                                label="Refresh jobs"
                                size="sm"
                                variant="ghost"
                                isIconOnly
                                icon={<Icon icon={ArrowPathIcon} size="xsm" />}
                                onClick={() => void onRefreshJobs()}
                              />
                            </HStack>

                            <StackItem size="fill" style={styles.drawerContent}>
                              {activeDrawerTab === "queue" &&
                                (jobs.length === 0 ? (
                                  <EmptyState
                                    title="No Jobs submitted yet"
                                    description="Configure Source Media, Mask Regions, and Output Folder to run a LaMa watermark removal Job."
                                    isCompact
                                  />
                                ) : (
                                  <VStack gap={3}>
                                    {jobs.map((job) => {
                                      const pct =
                                        job.total > 0
                                          ? Math.round(
                                              (job.completed / job.total) * 100
                                            )
                                          : 0;
                                      return (
                                        <VStack key={job.id} gap={1}>
                                          <HStack
                                            hAlign="between"
                                            vAlign="center"
                                            gap={2}
                                          >
                                            <HStack gap={2} vAlign="center">
                                              <Text
                                                type="body"
                                                weight="semibold"
                                              >
                                                {job.id}
                                              </Text>
                                              <Badge
                                                label={job.state}
                                                variant={jobBadgeVariant(
                                                  job.state
                                                )}
                                              />
                                              {job.private_mode && (
                                                <Badge
                                                  label="Private"
                                                  variant="purple"
                                                />
                                              )}
                                              {job.untranslated_count > 0 && (
                                                <Badge
                                                  label={`Untranslated: ${job.untranslated_count}`}
                                                  variant="warning"
                                                />
                                              )}
                                              {job.stage_order.length > 0 && (
                                                <Badge
                                                  label={`${job.completed_stages.length}/${job.stage_order.length} Stages`}
                                                  variant={
                                                    job.completed_stages
                                                      .length ===
                                                    job.stage_order.length
                                                      ? "success"
                                                      : "neutral"
                                                  }
                                                />
                                              )}
                                            </HStack>
                                            <HStack gap={2} vAlign="center">
                                              {job.resumable && (
                                                <Button
                                                  label="Resume (Skip Completed)"
                                                  size="sm"
                                                  variant="primary"
                                                  icon={
                                                    <Icon
                                                      icon={PlayIcon}
                                                      size="xsm"
                                                    />
                                                  }
                                                  isLoading={
                                                    resumingJobId === job.id
                                                  }
                                                  isDisabled={
                                                    hasRunningJob ||
                                                    resumingJobId !== null
                                                  }
                                                  onClick={() =>
                                                    handleResumeJob(job.id)
                                                  }
                                                />
                                              )}
                                              {job.state === "running" && (
                                                <Button
                                                  label="Cancel"
                                                  size="sm"
                                                  variant="destructive"
                                                  icon={
                                                    <Icon
                                                      icon={StopIcon}
                                                      size="xsm"
                                                    />
                                                  }
                                                  onClick={() =>
                                                    handleCancelJob(job.id)
                                                  }
                                                />
                                              )}
                                            </HStack>
                                          </HStack>
                                          {job.stage_order.length > 0 && (
                                            <Text
                                              type="supporting"
                                              color="secondary"
                                            >
                                              Stages:{" "}
                                              {job.stage_order
                                                .map(stageLabel)
                                                .join(" -> ")}
                                              {job.completed_stages.length > 0
                                                ? ` · Checkpoints: ${job.completed_stages
                                                    .map(stageLabel)
                                                    .join(", ")}`
                                                : ""}
                                            </Text>
                                          )}
                                          <Text
                                            type="supporting"
                                            color="secondary"
                                          >
                                            Phase: {job.phase}
                                            {job.message
                                              ? ` — ${job.message}`
                                              : ""}
                                            {job.failure
                                              ? ` — Error: ${job.failure}`
                                              : ""}
                                          </Text>
                                          {job.state === "running" && (
                                            <ProgressBar
                                              label={`Progress for ${job.id}`}
                                              value={pct}
                                              max={100}
                                              hasValueLabel
                                              isLabelHidden
                                            />
                                          )}
                                          {job.outputs.map((artifact) => (
                                            <HStack
                                              key={artifact.path}
                                              gap={2}
                                              vAlign="center"
                                            >
                                              <Badge
                                                label={
                                                  artifact.kind === "video"
                                                    ? "Video"
                                                    : "SubtitleTrack"
                                                }
                                                variant={
                                                  artifact.kind === "video"
                                                    ? "info"
                                                    : "teal"
                                                }
                                              />
                                              <Text
                                                type="supporting"
                                                color="secondary"
                                              >
                                                {artifact.path}
                                              </Text>
                                            </HStack>
                                          ))}
                                          <Divider />
                                        </VStack>
                                      );
                                    })}
                                  </VStack>
                                ))}

                              {activeDrawerTab === "outputs" &&
                                (completedOutputs.length === 0 ? (
                                  <EmptyState
                                    title="No Output Artifacts yet"
                                    description="Completed NVENC video outputs appear here with their file paths."
                                    isCompact
                                  />
                                ) : (
                                  <List density="compact">
                                    {completedOutputs.map((entry) => (
                                      <ListItem
                                        key={`${entry.jobId}-${entry.artifact.path}`}
                                        label={entry.artifact.path}
                                        description={`Job ${entry.jobId} · ${entry.artifact.kind}`}
                                        startContent={
                                          <Icon
                                            icon={
                                              entry.artifact.kind === "video"
                                                ? FilmIcon
                                                : DocumentTextIcon
                                            }
                                            size="sm"
                                          />
                                        }
                                        endContent={
                                          <HStack gap={1} vAlign="center">
                                            <Badge
                                              label={
                                                entry.artifact.kind === "video"
                                                  ? "Video"
                                                  : "SubtitleTrack"
                                              }
                                              variant={
                                                entry.artifact.kind === "video"
                                                  ? "info"
                                                  : "teal"
                                              }
                                            />
                                            {entry.privateMode && (
                                              <Badge
                                                label="Private"
                                                variant="purple"
                                              />
                                            )}
                                          </HStack>
                                        }
                                      />
                                    ))}
                                  </List>
                                ))}

                              {activeDrawerTab === "activity" &&
                                (activityLog.length === 0 ? (
                                  <EmptyState
                                    title="No activity recorded"
                                    description="Media probes, Preview Samples, and Job events appear here."
                                    isCompact
                                  />
                                ) : (
                                  <List density="compact">
                                    {activityLog.map((line, index) => (
                                      <ListItem
                                        key={`${index}-${line}`}
                                        label={line}
                                      />
                                    ))}
                                  </List>
                                ))}
                            </StackItem>
                          </Stack>
                        )}
                      </Stack>
                    </LayoutContent>
                  }
                  end={
                    isMobile ? undefined : (
                      <>
                        <ResizeHandle
                          direction="horizontal"
                          hasDivider
                          isReversed
                          isAlwaysVisible={false}
                          resizable={endPanel.props}
                          label="Resize Export inspector"
                        />
                        {!endPanel.isCollapsed && (
                          <LayoutPanel
                            width={endPanel.size}
                            hasDivider={false}
                            padding={4}
                          >
                            <Stack
                              direction="vertical"
                              gap={3}
                              style={styles.propertiesPanel}
                            >
                              <SegmentedControl
                                label="Inspector sections"
                                value={activeInspectorTab}
                                onChange={setActiveInspectorTab}
                                size="sm"
                                layout="fill"
                              >
                                <SegmentedControlItem
                                  label="Export"
                                  value="export"
                                />
                                <SegmentedControlItem
                                  label="Pipeline"
                                  value="pipeline"
                                />
                                <SegmentedControlItem
                                  label="Subtitles"
                                  value="subtitles"
                                />
                              </SegmentedControl>

                              {activeInspectorTab === "export" ? (
                                <Stack
                                  direction="vertical"
                                  gap={3}
                                  style={styles.propertiesContent}
                                >
                                  <VStack gap={2}>
                                    <HStack hAlign="between" vAlign="center">
                                      <Heading
                                        level={3}
                                        accessibilityLevel={2}
                                      >
                                        Hardware Tier
                                      </Heading>
                                      <Badge
                                        label={
                                          hardwareTierInfo
                                            ? hardwareTierInfo.detected
                                              ? hardwareTierInfo.tier_label
                                              : `${hardwareTierInfo.tier_label} (Fallback)`
                                            : "Detecting"
                                        }
                                        variant={
                                          hardwareTierInfo?.detected
                                            ? "info"
                                            : "neutral"
                                        }
                                      />
                                    </HStack>
                                    {hardwareTierInfo && (
                                      <Text type="supporting" color="secondary">
                                        {hardwareTierInfo.detected
                                          ? `GPU VRAM: ${hardwareTierInfo.total_vram_mb} MiB total · ${hardwareTierInfo.available_vram_mb} MiB free`
                                          : "GPU telemetry unavailable; conservative VRAM tier presets ready."}
                                      </Text>
                                    )}
                                    <Button
                                      label="Apply Tier Presets"
                                      size="sm"
                                      variant="secondary"
                                      icon={
                                        <Icon icon={SparklesIcon} size="xsm" />
                                      }
                                      isDisabled={!hardwareTierInfo}
                                      onClick={handleApplyTierPresets}
                                    />
                                  </VStack>

                                  <Divider />

                                  <VStack gap={1}>
                                    <HStack hAlign="between" vAlign="center">
                                      <Heading
                                        level={3}
                                        accessibilityLevel={2}
                                      >
                                        Active Pipeline
                                      </Heading>
                                      <Badge
                                        label={
                                          missingActiveEngines.length === 0
                                            ? "Ready"
                                            : "Install needed"
                                        }
                                        variant={
                                          missingActiveEngines.length === 0
                                            ? "success"
                                            : "warning"
                                        }
                                      />
                                    </HStack>
                                    <Text type="supporting" color="secondary">
                                      {[
                                        ...activeStageOrder.map((stage, idx) => {
                                          const eid =
                                            selectedEngineIdForStage(stage);
                                          return `${idx + 1}. ${STAGE_TITLES[stage]} (${ENGINE_LABELS[eid] ?? eid})`;
                                        }),
                                        ...(subtitleEnabled
                                          ? [`STT (${sttEngineId})`]
                                          : []),
                                      ].join(" -> ") || "No active stages"}
                                    </Text>
                                    {missingActiveEngines.length > 0 && (
                                      <Button
                                        label="Open Engine Settings"
                                        size="sm"
                                        variant="secondary"
                                        icon={
                                          <Icon
                                            icon={WrenchScrewdriverIcon}
                                            size="xsm"
                                          />
                                        }
                                        onClick={onOpenEngineSettings}
                                      />
                                    )}
                                  </VStack>

                                  <Divider />

                                  <Selector
                                    label="Final NVENC Codec"
                                    value={codec}
                                    onChange={(val) => {
                                      if (
                                        val === "hevc" ||
                                        val === "av1" ||
                                        val === "h264"
                                      ) {
                                        setCodec(val);
                                      }
                                    }}
                                    options={CODEC_OPTIONS}
                                  />

                                  <MetadataList style={styles.metadataCompact}>
                                    <MetadataListItem label="Intermediate">
                                      FFV1 lossless Checkpoint (.mkv)
                                    </MetadataListItem>
                                    <MetadataListItem label="Audio">
                                      Lossless passthrough (stream copy)
                                    </MetadataListItem>
                                  </MetadataList>

                                  <VStack gap={2}>
                                    <TextInput
                                      label="Output Folder"
                                      value={outputDirectory}
                                      onChange={setOutputDirectory}
                                      placeholder="Dedicated Output Artifact directory"
                                      size="sm"
                                    />
                                    <Button
                                      label="Choose Output Folder"
                                      size="sm"
                                      variant="secondary"
                                      icon={
                                        <Icon
                                          icon={FolderOpenIcon}
                                          size="xsm"
                                        />
                                      }
                                      onClick={handleBrowseOutputDir}
                                    />
                                  </VStack>

                                  <Divider />

                                  <VStack gap={2}>
                                    <Switch
                                      label="Private Mode (no history)"
                                      description="Leaves 0 SQLite records and auto-cleans random temp workspaces."
                                      value={privateMode}
                                      onChange={onPrivateModeChange}
                                      labelPosition="start"
                                      labelSpacing="spread"
                                    />
                                    {privateMode && (
                                      <HStack gap={2} vAlign="center">
                                        <Icon
                                          icon={ShieldCheckIcon}
                                          size="sm"
                                        />
                                        <Badge
                                          label="Private Mode Enabled"
                                          variant="purple"
                                        />
                                      </HStack>
                                    )}
                                  </VStack>

                                  <Stack
                                    direction="vertical"
                                    gap={2}
                                    style={styles.propertyActions}
                                  >
                                    <Button
                                      label="Run Job"
                                      variant="primary"
                                      icon={<Icon icon={PlayIcon} size="sm" />}
                                      isLoading={isSubmittingJob}
                                      onClick={handleSubmitJob}
                                    />
                                    <Button
                                      label="Preview Sample (1-5s)"
                                      variant="secondary"
                                      icon={<Icon icon={EyeIcon} size="sm" />}
                                      isLoading={isRunningPreview}
                                      isDisabled={
                                        isRunningPreview || hasRunningJob
                                      }
                                      tooltip={
                                        hasRunningJob
                                          ? "Wait for the active GPU Job to finish before running Preview Sample"
                                          : undefined
                                      }
                                      onClick={handleRunPreviewSample}
                                    />
                                  </Stack>
                                </Stack>
                              ) : activeInspectorTab === "pipeline" ? (
                                <VStack gap={3}>
                                  <HStack hAlign="between" vAlign="center">
                                    <Heading level={3} accessibilityLevel={2}>
                                      Stage Order
                                    </Heading>
                                    <Button
                                      label="Default Order"
                                      size="sm"
                                      variant="ghost"
                                      onClick={handleRestoreDefaultOrder}
                                    />
                                  </HStack>

                                  {hardwareTierInfo && (
                                    <HStack hAlign="between" vAlign="center">
                                      <Text type="supporting" color="secondary">
                                        Tier: {hardwareTierInfo.tier_label}
                                        {hardwareTierInfo.detected
                                          ? ` (${hardwareTierInfo.total_vram_mb} MiB)`
                                          : " (Fallback)"}
                                      </Text>
                                      <Button
                                        label="Apply Tier Presets"
                                        size="sm"
                                        variant="secondary"
                                        onClick={handleApplyTierPresets}
                                      />
                                    </HStack>
                                  )}

                                  <Divider />

                                  {stageOrder.map((stage, index) => {
                                    const title = STAGE_TITLES[stage];
                                    const activeEngineId =
                                      selectedEngineIdForStage(stage);
                                    const activeEngineName =
                                      ENGINE_LABELS[activeEngineId] ??
                                      activeEngineId;
                                    const isEnabled = enabledStages[stage];
                                    const engineItem =
                                      enginesById.get(activeEngineId);
                                    return (
                                      <VStack key={stage} gap={2}>
                                        <HStack
                                          hAlign="between"
                                          vAlign="center"
                                          gap={2}
                                        >
                                          <StackItem size="fill">
                                            <Switch
                                              label={`${index + 1}. ${title}`}
                                              description={`${activeEngineName} (${activeEngineId})`}
                                              value={isEnabled}
                                              isDisabled={
                                                isEnabled &&
                                                !subtitleEnabled &&
                                                activeStageOrder.length <= 1
                                              }
                                              onChange={(checked) =>
                                                handleToggleStage(
                                                  stage,
                                                  checked
                                                )
                                              }
                                              size="sm"
                                            />
                                          </StackItem>
                                          <HStack gap={1} vAlign="center">
                                            <Button
                                              label={`Move ${title} up`}
                                              size="sm"
                                              variant="ghost"
                                              isIconOnly
                                              isDisabled={index === 0}
                                              icon={
                                                <Icon
                                                  icon={ArrowUpIcon}
                                                  size="xsm"
                                                />
                                              }
                                              onClick={() =>
                                                handleMoveStage(index, -1)
                                              }
                                            />
                                            <Button
                                              label={`Move ${title} down`}
                                              size="sm"
                                              variant="ghost"
                                              isIconOnly
                                              isDisabled={
                                                index === stageOrder.length - 1
                                              }
                                              icon={
                                                <Icon
                                                  icon={ArrowDownIcon}
                                                  size="xsm"
                                                />
                                              }
                                              onClick={() =>
                                                handleMoveStage(index, 1)
                                              }
                                            />
                                          </HStack>
                                        </HStack>

                                        {isEnabled && (
                                          <VStack gap={2}>
                                            <HStack
                                              hAlign="between"
                                              vAlign="center"
                                            >
                                              <Text
                                                type="supporting"
                                                color="secondary"
                                              >
                                                Status:{" "}
                                                {engineItem?.installed
                                                  ? "Installed"
                                                  : "Install required"}
                                              </Text>
                                              {engineItem && (
                                                <Text
                                                  type="supporting"
                                                  color="secondary"
                                                >
                                                  Min VRAM:{" "}
                                                  {engineItem.min_vram_mb} MB
                                                </Text>
                                              )}
                                            </HStack>

                                            {stage === "watermark_removal" && (
                                              <VStack gap={2}>
                                                <Selector
                                                  label="Watermark Engine"
                                                  value={watermarkEngineId}
                                                  onChange={(val) => {
                                                    if (
                                                      val ===
                                                        "watermark-lama" ||
                                                      val ===
                                                        "watermark-diffueraser"
                                                    ) {
                                                      setWatermarkEngineId(val);
                                                    }
                                                  }}
                                                  options={
                                                    WATERMARK_ENGINE_OPTIONS
                                                  }
                                                  size="sm"
                                                />
                                                <Text
                                                  type="supporting"
                                                  color="secondary"
                                                >
                                                  Mask Regions configured:{" "}
                                                  {maskRegions.length} (edit in
                                                  left panel)
                                                </Text>
                                                <NumberInput
                                                  label="Crop padding"
                                                  value={cropPadding}
                                                  onChange={(val) => {
                                                    hasManualPresetEditsRef.current = true;
                                                    setCropPadding(val);
                                                  }}
                                                  min={0}
                                                  max={256}
                                                  step={8}
                                                  units="px"
                                                  size="sm"
                                                  isIntegerOnly
                                                />
                                                {watermarkEngineId ===
                                                  "watermark-diffueraser" && (
                                                  <VStack gap={2}>
                                                    <NumberInput
                                                      label="Chunk frames"
                                                      value={diffuChunkFrames}
                                                      onChange={(val) => {
                                                        hasManualPresetEditsRef.current = true;
                                                        setDiffuChunkFrames(
                                                          val
                                                        );
                                                      }}
                                                      min={1}
                                                      max={64}
                                                      step={1}
                                                      size="sm"
                                                      isIntegerOnly
                                                    />
                                                    <NumberInput
                                                      label="Max image size"
                                                      value={diffuMaxImgSize}
                                                      onChange={(val) => {
                                                        hasManualPresetEditsRef.current = true;
                                                        setDiffuMaxImgSize(val);
                                                      }}
                                                      min={256}
                                                      max={4096}
                                                      step={64}
                                                      units="px"
                                                      size="sm"
                                                      isIntegerOnly
                                                    />
                                                    <NumberInput
                                                      label="Inference steps"
                                                      value={
                                                        diffuInferenceSteps
                                                      }
                                                      onChange={(val) => {
                                                        hasManualPresetEditsRef.current = true;
                                                        setDiffuInferenceSteps(
                                                          val
                                                        );
                                                      }}
                                                      min={1}
                                                      max={50}
                                                      step={1}
                                                      size="sm"
                                                      isIntegerOnly
                                                    />
                                                    <TextInput
                                                      label="Model weights path (optional)"
                                                      value={diffuModelPath}
                                                      onChange={
                                                        setDiffuModelPath
                                                      }
                                                      placeholder="Default app data cache"
                                                      size="sm"
                                                    />
                                                  </VStack>
                                                )}
                                                <Switch
                                                  label="Dry-run inpaint (no weights)"
                                                  value={dryRunInpaint}
                                                  onChange={setDryRunInpaint}
                                                  labelPosition="start"
                                                  labelSpacing="spread"
                                                  size="sm"
                                                />
                                              </VStack>
                                            )}

                                            {stage === "mosaic_restoration" && (
                                              <VStack gap={2}>
                                                <Selector
                                                  label="Mosaic Engine"
                                                  value={mosaicEngineId}
                                                  onChange={(val) => {
                                                    if (
                                                      val ===
                                                        "mosaic-kukkiri-kiyo-v4" ||
                                                      val ===
                                                        "mosaic-kukkiri-kiyo-ltx-v12"
                                                    ) {
                                                      setMosaicEngineId(val);
                                                    }
                                                  }}
                                                  options={MOSAIC_ENGINE_OPTIONS}
                                                  size="sm"
                                                />
                                                <Selector
                                                  label="Sensitivity"
                                                  value={mosaicSensitivity}
                                                  onChange={(val) => {
                                                    if (
                                                      val === "low" ||
                                                      val === "medium" ||
                                                      val === "high"
                                                    ) {
                                                      hasManualPresetEditsRef.current = true;
                                                      setMosaicSensitivity(val);
                                                    }
                                                  }}
                                                  options={SENSITIVITY_OPTIONS}
                                                  size="sm"
                                                />
                                                {mosaicEngineId ===
                                                  "mosaic-kukkiri-kiyo-ltx-v12" && (
                                                  <VStack gap={2}>
                                                    <Banner
                                                      status="warning"
                                                      title="LTX-2.5 weights & memory"
                                                      description="Approx. 17 GB weights download, 32 GB RAM recommended, LTX-2.x Community License."
                                                    />
                                                    <Selector
                                                      label="Staged mode"
                                                      value={ltxStagedMode}
                                                      onChange={(val) => {
                                                        if (
                                                          val === "auto" ||
                                                          val === "single" ||
                                                          val === "staged"
                                                        ) {
                                                          hasManualPresetEditsRef.current = true;
                                                          setLtxStagedMode(val);
                                                        }
                                                      }}
                                                      options={
                                                        LTX_STAGED_MODE_OPTIONS
                                                      }
                                                      size="sm"
                                                    />
                                                    <NumberInput
                                                      label="Staged passes"
                                                      value={ltxStagedPasses}
                                                      onChange={(val) => {
                                                        hasManualPresetEditsRef.current = true;
                                                        setLtxStagedPasses(val);
                                                      }}
                                                      min={1}
                                                      max={8}
                                                      step={1}
                                                      size="sm"
                                                      isIntegerOnly
                                                    />
                                                  </VStack>
                                                )}
                                                <Switch
                                                  label="Skip pre-check (--skip-check)"
                                                  description="이미 복원되었거나 얇은 모자이크로 판정되어 건너뛰는 영상도 강제로 복원합니다."
                                                  value={mosaicSkipCheck}
                                                  onChange={setMosaicSkipCheck}
                                                  labelPosition="start"
                                                  labelSpacing="spread"
                                                  size="sm"
                                                />
                                                <Switch
                                                  label="Dry-run restore (no weights)"
                                                  value={dryRunRestore}
                                                  onChange={setDryRunRestore}
                                                  labelPosition="start"
                                                  labelSpacing="spread"
                                                  size="sm"
                                                />
                                              </VStack>
                                            )}

                                            {stage === "upscaling" && (
                                              <VStack gap={2}>
                                                <Selector
                                                  label="Upscale Engine"
                                                  value={upscaleEngineId}
                                                  onChange={(val) => {
                                                    if (
                                                      val === "upscale-tspan" ||
                                                      val ===
                                                        "upscale-seedvr2-3b" ||
                                                      val ===
                                                        "upscale-seedvr2-7b"
                                                    ) {
                                                      setUpscaleEngineId(val);
                                                      if (
                                                        hardwareTierInfo &&
                                                        (val ===
                                                          "upscale-seedvr2-3b" ||
                                                          val ===
                                                            "upscale-seedvr2-7b")
                                                      ) {
                                                        applySeedVr2Preset(
                                                          hardwareTierInfo,
                                                          val,
                                                          false
                                                        );
                                                      }
                                                    }
                                                  }}
                                                  options={
                                                    UPSCALE_ENGINE_OPTIONS
                                                  }
                                                  size="sm"
                                                />
                                                <Selector
                                                  label="Upscale Factor"
                                                  value={String(tspanScale)}
                                                  onChange={(val) => {
                                                    if (
                                                      val === "2" ||
                                                      val === "4"
                                                    ) {
                                                      hasManualPresetEditsRef.current = true;
                                                      setTspanScale(
                                                        Number(
                                                          val
                                                        ) as TspanScale
                                                      );
                                                    }
                                                  }}
                                                  options={SCALE_OPTIONS}
                                                  size="sm"
                                                />
                                                {upscaleEngineId ===
                                                "upscale-tspan" ? (
                                                  <VStack gap={2}>
                                                    <NumberInput
                                                      label="Tile size"
                                                      value={tspanTileSize}
                                                      onChange={(val) => {
                                                        hasManualPresetEditsRef.current = true;
                                                        setTspanTileSize(val);
                                                      }}
                                                      min={64}
                                                      max={2048}
                                                      step={64}
                                                      units="px"
                                                      size="sm"
                                                      isIntegerOnly
                                                    />
                                                    <NumberInput
                                                      label="Tile overlap"
                                                      value={tspanTileOverlap}
                                                      onChange={(val) => {
                                                        hasManualPresetEditsRef.current = true;
                                                        setTspanTileOverlap(
                                                          val
                                                        );
                                                      }}
                                                      min={0}
                                                      max={1023}
                                                      step={8}
                                                      units="px"
                                                      size="sm"
                                                      isIntegerOnly
                                                    />
                                                    <TextInput
                                                      label="Model weights path (optional)"
                                                      value={tspanModelPath}
                                                      onChange={
                                                        setTspanModelPath
                                                      }
                                                      placeholder="Default app data cache"
                                                      size="sm"
                                                    />
                                                  </VStack>
                                                ) : (
                                                  <VStack gap={2}>
                                                    <Banner
                                                      status="info"
                                                      title="SeedVR2 runtime & 16 GB VRAM note"
                                                      description="Keep VAE decode tile <= 512 on 16 GB VRAM. Real inference requires the NumZ SeedVR2 runtime package and local model weights."
                                                    />
                                                    <Selector
                                                      label="Precision"
                                                      value={seedPrecision}
                                                      onChange={(val) => {
                                                        if (
                                                          val === "fp8" ||
                                                          val === "bf16" ||
                                                          val === "fp16"
                                                        ) {
                                                          hasManualPresetEditsRef.current = true;
                                                          setSeedPrecision(val);
                                                        }
                                                      }}
                                                      options={
                                                        SEEDVR2_PRECISION_OPTIONS
                                                      }
                                                      size="sm"
                                                    />
                                                    <Selector
                                                      label="Color correction"
                                                      value={
                                                        seedColorCorrection
                                                      }
                                                      onChange={(val) => {
                                                        if (
                                                          val === "lab" ||
                                                          val === "none"
                                                        ) {
                                                          hasManualPresetEditsRef.current = true;
                                                          setSeedColorCorrection(
                                                            val
                                                          );
                                                        }
                                                      }}
                                                      options={
                                                        SEEDVR2_COLOR_CORRECTION_OPTIONS
                                                      }
                                                      size="sm"
                                                    />
                                                    <NumberInput
                                                      label="VAE encode tile size"
                                                      value={seedEncodeTile}
                                                      onChange={(val) => {
                                                        hasManualPresetEditsRef.current = true;
                                                        setSeedEncodeTile(val);
                                                      }}
                                                      min={128}
                                                      max={2048}
                                                      step={64}
                                                      units="px"
                                                      size="sm"
                                                      isIntegerOnly
                                                    />
                                                    <NumberInput
                                                      label="VAE decode tile size"
                                                      value={seedDecodeTile}
                                                      onChange={(val) => {
                                                        hasManualPresetEditsRef.current = true;
                                                        setSeedDecodeTile(val);
                                                      }}
                                                      min={128}
                                                      max={2048}
                                                      step={64}
                                                      units="px"
                                                      size="sm"
                                                      isIntegerOnly
                                                    />
                                                    <NumberInput
                                                      label="VAE overlap"
                                                      value={seedVaeOverlap}
                                                      onChange={(val) => {
                                                        hasManualPresetEditsRef.current = true;
                                                        setSeedVaeOverlap(val);
                                                      }}
                                                      min={0}
                                                      max={511}
                                                      step={16}
                                                      units="px"
                                                      size="sm"
                                                      isIntegerOnly
                                                    />
                                                    <Selector
                                                      label="Batch size (4n+1)"
                                                      value={String(
                                                        seedBatchSize
                                                      )}
                                                      onChange={(val) => {
                                                        const parsed =
                                                          Number(val);
                                                        if (
                                                          isValidFourNPlusOne(
                                                            parsed
                                                          )
                                                        ) {
                                                          hasManualPresetEditsRef.current = true;
                                                          setSeedBatchSize(
                                                            parsed
                                                          );
                                                        }
                                                      }}
                                                      options={
                                                        SEEDVR2_BATCH_SIZE_OPTIONS
                                                      }
                                                      size="sm"
                                                    />
                                                    <NumberInput
                                                      label="Blocks to swap"
                                                      value={seedBlocksToSwap}
                                                      onChange={(val) => {
                                                        hasManualPresetEditsRef.current = true;
                                                        setSeedBlocksToSwap(
                                                          val
                                                        );
                                                      }}
                                                      min={0}
                                                      max={32}
                                                      step={1}
                                                      size="sm"
                                                      isIntegerOnly
                                                    />
                                                    <TextInput
                                                      label="Model weights path (optional)"
                                                      value={seedModelPath}
                                                      onChange={
                                                        setSeedModelPath
                                                      }
                                                      placeholder="Default app data cache"
                                                      size="sm"
                                                    />
                                                  </VStack>
                                                )}
                                                <Switch
                                                  label="Dry-run upscale (bicubic)"
                                                  value={dryRunUpscale}
                                                  onChange={setDryRunUpscale}
                                                  labelPosition="start"
                                                  labelSpacing="spread"
                                                  size="sm"
                                                />
                                              </VStack>
                                            )}
                                          </VStack>
                                        )}
                                        <Divider />
                                      </VStack>
                                    );
                                  })}

                                  <List density="compact">
                                    <ListItem
                                      label="Final Encode"
                                      description={`NVENC ${codec.toUpperCase()} + original audio passthrough`}
                                      startContent={
                                        <Icon icon={FilmIcon} size="sm" />
                                      }
                                    />
                                  </List>

                                  {missingActiveEngines.length > 0 && (
                                    <Button
                                      label="Install Missing Engines"
                                      size="sm"
                                      variant="secondary"
                                      icon={
                                        <Icon icon={CpuChipIcon} size="xsm" />
                                      }
                                      onClick={onOpenEngineSettings}
                                    />
                                  )}
                                </VStack>
                              ) : null}

                              {activeInspectorTab === "subtitles" && (
                                <VStack gap={3}>
                                  <Heading level={3} accessibilityLevel={2}>
                                    Subtitle & Dual Translation
                                  </Heading>
                                  <Switch
                                    label="Enable STT & Subtitles"
                                    description="Works alongside video Stages or as a standalone subtitle-only Job."
                                    value={subtitleEnabled}
                                    onChange={setSubtitleEnabled}
                                    labelPosition="start"
                                    labelSpacing="spread"
                                    size="sm"
                                  />
                                  {subtitleEnabled && (
                                    <VStack gap={3}>
                                      <Selector
                                        label="STT Engine"
                                        value={sttEngineId}
                                        onChange={(val) => {
                                          if (
                                            val === "stt-kotoba-whisper" ||
                                            val === "stt-whisperx"
                                          ) {
                                            setSttEngineId(val);
                                          }
                                        }}
                                        options={STT_ENGINE_OPTIONS}
                                        size="sm"
                                      />
                                      <HStack gap={2}>
                                        <StackItem size="fill">
                                          <TextInput
                                            label="Source lang"
                                            value={sourceLanguage}
                                            onChange={setSourceLanguage}
                                            placeholder="ja"
                                            size="sm"
                                          />
                                        </StackItem>
                                        <StackItem size="fill">
                                          <TextInput
                                            label="Target lang"
                                            value={targetLanguage}
                                            onChange={setTargetLanguage}
                                            placeholder="ko"
                                            size="sm"
                                          />
                                        </StackItem>
                                      </HStack>
                                      <Switch
                                        label="Dry-run STT (synthetic cues)"
                                        value={dryRunStt}
                                        onChange={setDryRunStt}
                                        labelPosition="start"
                                        labelSpacing="spread"
                                        size="sm"
                                      />
                                      <Divider />
                                      <Selector
                                        label="Remote Translation Profile"
                                        value={remoteProfileId}
                                        onChange={(val) => {
                                          setRemoteProfileId(val ?? "");
                                          setApprovePrivateRemote(false);
                                        }}
                                        options={remoteProfileOptions}
                                        size="sm"
                                      />
                                      <Selector
                                        label="Local Fallback Profile"
                                        value={localProfileId}
                                        onChange={(val) =>
                                          setLocalProfileId(val ?? "")
                                        }
                                        options={localProfileOptions}
                                        size="sm"
                                      />
                                      <Switch
                                        label="Local Only (100% offline)"
                                        description="Skip remote APIs and run translation exclusively on loopback."
                                        value={localOnly}
                                        onChange={(checked) => {
                                          setLocalOnly(checked);
                                          setApprovePrivateRemote(false);
                                        }}
                                        labelPosition="start"
                                        labelSpacing="spread"
                                        size="sm"
                                      />
                                      <Selector
                                        label="Term Dictionary"
                                        value={dictionaryName}
                                        onChange={(val) =>
                                          setDictionaryName(val ?? "")
                                        }
                                        options={dictionaryOptions}
                                        size="sm"
                                      />
                                      <Button
                                        label="Manage Profiles & Dictionaries"
                                        size="sm"
                                        variant="secondary"
                                        onClick={onOpenEngineSettings}
                                      />
                                      {privateMode && remoteProfileId && !localOnly && (
                                        <VStack gap={2}>
                                          <Banner
                                            status="warning"
                                            title="Remote translation blocked in Private Mode"
                                            description="Private Mode blocks remote API calls by default. Explicitly approve below to allow this origin for this Job only (not saved)."
                                          />
                                          <Switch
                                            label="Allow Remote Translation for This Job Only (Not Saved)"
                                            value={approvePrivateRemote}
                                            onChange={setApprovePrivateRemote}
                                            labelPosition="start"
                                            labelSpacing="spread"
                                            size="sm"
                                          />
                                        </VStack>
                                      )}
                                      <Divider />
                                      <Heading level={4} accessibilityLevel={3}>
                                        Subtitle Outputs
                                      </Heading>
                                      <Switch
                                        label="Write external .srt"
                                        value={writeSrt}
                                        onChange={setWriteSrt}
                                        labelPosition="start"
                                        labelSpacing="spread"
                                        size="sm"
                                      />
                                      <Switch
                                        label="Dual Subtitles (.dual.srt)"
                                        value={dualSubtitles}
                                        onChange={setDualSubtitles}
                                        labelPosition="start"
                                        labelSpacing="spread"
                                        size="sm"
                                      />
                                      <Switch
                                        label="Soft Mux into video"
                                        description={
                                          activeStageOrder.length === 0
                                            ? "Enable a video Stage to soft-mux subtitles into the output container."
                                            : "Embeds mov_text (.mp4) or srt (.mkv) track without burning pixels."
                                        }
                                        value={softMux}
                                        isDisabled={activeStageOrder.length === 0}
                                        onChange={setSoftMux}
                                        labelPosition="start"
                                        labelSpacing="spread"
                                        size="sm"
                                      />
                                    </VStack>
                                  )}
                                </VStack>
                              )}
                            </Stack>
                          </LayoutPanel>
                        )}
                      </>
                    )
                  }
                />
              </LayoutContent>
            }
          />
        </LayoutContent>
      }
    />
  );
}
