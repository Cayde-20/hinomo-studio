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
  CheckCircleIcon,
  CpuChipIcon,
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
  MediaInfo,
  MosaicSensitivity,
  NormalizedMaskRegion,
  NvencCodec,
  PreviewSampleResponse,
  TspanScale,
  VideoStage,
  VideoStageInput,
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

const STAGE_META: Record<
  VideoStage,
  { title: string; engineId: string; engineName: string }
> = {
  watermark_removal: {
    title: "Watermark Removal",
    engineId: "watermark-lama",
    engineName: "LaMa",
  },
  mosaic_restoration: {
    title: "Mosaic Restoration",
    engineId: "mosaic-kukkiri-kiyo-v4",
    engineName: "kukkiri kiyo-v4",
  },
  upscaling: {
    title: "Upscaling",
    engineId: "upscale-tspan",
    engineName: "TSPAN",
  },
};

interface WorkbenchPageProps {
  engines: EngineCatalogItem[];
  jobs: JobSummary[];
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

  const [maskRegions, setMaskRegions] = useState<NormalizedMaskRegion[]>([]);
  const [selectedRegionIndex, setSelectedRegionIndex] = useState<number | null>(
    null
  );
  const [cropPadding, setCropPadding] = useState(64);
  const [dryRunInpaint, setDryRunInpaint] = useState(false);

  const [mosaicSensitivity, setMosaicSensitivity] =
    useState<MosaicSensitivity>("high");
  const [dryRunRestore, setDryRunRestore] = useState(false);

  const [tspanScale, setTspanScale] = useState<TspanScale>(2);
  const [tspanTileSize, setTspanTileSize] = useState(512);
  const [tspanTileOverlap, setTspanTileOverlap] = useState(32);
  const [tspanModelPath, setTspanModelPath] = useState("");
  const [dryRunUpscale, setDryRunUpscale] = useState(false);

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

  const applyTierPresetsFromInfo = useCallback(
    (info: HardwareTierInfo) => {
      const lamaPreset = info.recommended_params["watermark-lama"];
      if (lamaPreset && typeof lamaPreset.crop_padding === "number") {
        setCropPadding(lamaPreset.crop_padding);
      }
      const kukkiriPreset = info.recommended_params["mosaic-kukkiri-kiyo-v4"];
      if (
        kukkiriPreset &&
        (kukkiriPreset.sensitivity === "low" ||
          kukkiriPreset.sensitivity === "medium" ||
          kukkiriPreset.sensitivity === "high")
      ) {
        setMosaicSensitivity(kukkiriPreset.sensitivity);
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
    },
    []
  );

  useEffect(() => {
    let active = true;
    void detectHardwareTier()
      .then((info) => {
        if (!active) return;
        setHardwareTierInfo(info);
        if (!hasManualPresetEditsRef.current) {
          applyTierPresetsFromInfo(info);
        }
      })
      .catch(() => {
        // Fallback already handled inside bridge/backend.
      });
    return () => {
      active = false;
    };
  }, [applyTierPresetsFromInfo]);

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

  const missingActiveEngines = useMemo(
    () =>
      activeStageOrder
        .map((stage) => enginesById.get(STAGE_META[stage].engineId))
        .filter((engine): engine is EngineCatalogItem =>
          Boolean(engine && !engine.installed)
        ),
    [activeStageOrder, enginesById]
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
      body: `Applied ${hardwareTierInfo.tier_label} tier presets (crop padding, sensitivity, TSPAN tile size).`,
      uniqueID: "tier-presets-applied",
    });
  };

  const handleToggleStage = (stage: VideoStage, enabled: boolean) => {
    if (!enabled && activeStageOrder.length <= 1 && enabledStages[stage]) {
      showToast({
        body: "At least one video Stage must remain enabled.",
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
    if (activeStageOrder.length === 0) {
      showToast({
        body: "Enable at least one video Stage before submitting a Job.",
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
      enabledStages.upscaling &&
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
          return {
            stage: "watermark_removal",
            engine_id: "watermark-lama",
            mask_regions: maskRegions,
            crop_padding: cropPadding,
            dry_run_inpaint: dryRunInpaint,
          };
        case "mosaic_restoration":
          return {
            stage: "mosaic_restoration",
            engine_id: "mosaic-kukkiri-kiyo-v4",
            model: "kiyo-v4",
            sensitivity: mosaicSensitivity,
            dry_run_restore: dryRunRestore,
          };
        case "upscaling":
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
        mask_regions: maskRegions,
        crop_padding: cropPadding,
        codec,
        private_mode: privateMode,
        dry_run_inpaint: dryRunInpaint,
      });
      onJobSubmitted(summary);
      setActiveDrawerTab("queue");
      showToast({
        body: privateMode
          ? `Job ${summary.id} started in Private Mode (no SQLite history)`
          : `Job ${summary.id} queued (${activeStageOrder.map(stageLabel).join(" -> ")} -> NVENC ${codec.toUpperCase()})`,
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
                                            <Text
                                              key={artifact.path}
                                              type="supporting"
                                              color="secondary"
                                            >
                                              Output Artifact: {artifact.path}
                                            </Text>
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
                                            icon={CheckCircleIcon}
                                            size="sm"
                                          />
                                        }
                                        endContent={
                                          entry.privateMode ? (
                                            <Badge
                                              label="Private"
                                              variant="purple"
                                            />
                                          ) : undefined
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
                                      {activeStageOrder
                                        .map(
                                          (stage, idx) =>
                                            `${idx + 1}. ${STAGE_META[stage].title} (${STAGE_META[stage].engineName})`
                                        )
                                        .join(" -> ")}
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
                              ) : (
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
                                    const meta = STAGE_META[stage];
                                    const isEnabled = enabledStages[stage];
                                    const engineItem = enginesById.get(
                                      meta.engineId
                                    );
                                    return (
                                      <VStack key={stage} gap={2}>
                                        <HStack
                                          hAlign="between"
                                          vAlign="center"
                                          gap={2}
                                        >
                                          <StackItem size="fill">
                                            <Switch
                                              label={`${index + 1}. ${meta.title}`}
                                              description={`${meta.engineName} (${meta.engineId})`}
                                              value={isEnabled}
                                              isDisabled={
                                                isEnabled &&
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
                                              label={`Move ${meta.title} up`}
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
                                              label={`Move ${meta.title} down`}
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
                                                  label="Upscale Factor"
                                                  value={String(tspanScale)}
                                                  onChange={(val) => {
                                                    if (
                                                      val === "2" ||
                                                      val === "4"
                                                    ) {
                                                      hasManualPresetEditsRef.current = true;
                                                      setTspanScale(
                                                        Number(val) as TspanScale
                                                      );
                                                    }
                                                  }}
                                                  options={SCALE_OPTIONS}
                                                />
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
                                                    setTspanTileOverlap(val);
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
                                                  onChange={setTspanModelPath}
                                                  placeholder="Default app data cache"
                                                  size="sm"
                                                />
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
