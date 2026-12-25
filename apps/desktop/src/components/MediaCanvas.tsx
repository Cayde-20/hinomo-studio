import {
  useRef,
  useState,
  type CSSProperties,
  type PointerEvent,
} from "react";
import { Card } from "@astryxdesign/core/Card";
import { Center } from "@astryxdesign/core/Center";
import { EmptyState } from "@astryxdesign/core/EmptyState";
import { Icon } from "@astryxdesign/core/Icon";
import { HStack, Stack, VStack } from "@astryxdesign/core/Layout";
import { Slider } from "@astryxdesign/core/Slider";
import { Badge } from "@astryxdesign/core/Badge";
import { Text } from "@astryxdesign/core/Text";
import { FilmIcon } from "@heroicons/react/24/outline";
import type { NormalizedMaskRegion, PreviewFramePair } from "../lib/types";
import { formatDurationMs } from "../lib/tauriBridge";

const MIN_REGION_SIZE = 0.01;

const canvasStyles: Record<string, CSSProperties> = {
  viewportCard: {
    position: "relative",
    overflow: "hidden",
    backgroundColor: "var(--color-background-surface)",
  },
  mediaStage: {
    position: "relative",
    width: "100%",
    userSelect: "none",
  },
  frameImage: {
    display: "block",
    width: "100%",
    height: "auto",
    pointerEvents: "none",
    userSelect: "none",
  },
  afterLayer: {
    position: "absolute",
    inset: 0,
    width: "100%",
    height: "100%",
    objectFit: "contain",
    pointerEvents: "none",
    userSelect: "none",
  },
  overlaySvg: {
    position: "absolute",
    inset: 0,
    width: "100%",
    height: "100%",
    cursor: "crosshair",
    touchAction: "none",
  },
  splitGuideSvg: {
    position: "absolute",
    inset: 0,
    width: "100%",
    height: "100%",
    pointerEvents: "none",
  },
  emptyCenter: {
    minHeight: "var(--spacing-10)",
    paddingBlock: "var(--spacing-10)",
  },
};

function clamp01(value: number): number {
  return Math.min(1, Math.max(0, value));
}

function round4(value: number): number {
  return Math.round(value * 10000) / 10000;
}

export function buildNormalizedMaskRegion(
  origin: [number, number],
  current: [number, number]
): NormalizedMaskRegion {
  const x = round4(clamp01(Math.min(origin[0], current[0])));
  const y = round4(clamp01(Math.min(origin[1], current[1])));
  const rawW = clamp01(Math.abs(current[0] - origin[0]));
  const rawH = clamp01(Math.abs(current[1] - origin[1]));
  const maxW = Math.max(0, Math.round((1 - x) * 10000) / 10000);
  const maxH = Math.max(0, Math.round((1 - y) * 10000) / 10000);
  let w = round4(Math.min(rawW, maxW));
  let h = round4(Math.min(rawH, maxH));
  if (x + w > 1) {
    w = Math.max(0, Math.floor((1 - x) * 10000) / 10000);
  }
  if (y + h > 1) {
    h = Math.max(0, Math.floor((1 - y) * 10000) / 10000);
  }
  return [x, y, w, h];
}

interface MaskEditorCanvasProps {
  frameDataUrl: string | null;
  maskRegions: NormalizedMaskRegion[];
  selectedRegionIndex: number | null;
  onAddRegion: (region: NormalizedMaskRegion) => void;
  onSelectRegion: (index: number | null) => void;
}

export function MaskEditorCanvas({
  frameDataUrl,
  maskRegions,
  selectedRegionIndex,
  onAddRegion,
  onSelectRegion,
}: MaskEditorCanvasProps) {
  const svgRef = useRef<SVGSVGElement | null>(null);
  const [dragOrigin, setDragOrigin] = useState<[number, number] | null>(null);
  const [dragCurrent, setDragCurrent] = useState<[number, number] | null>(null);

  const normalizedPoint = (
    event: PointerEvent<SVGSVGElement>
  ): [number, number] | null => {
    const svg = svgRef.current;
    if (!svg) return null;
    const rect = svg.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return null;
    return [
      clamp01((event.clientX - rect.left) / rect.width),
      clamp01((event.clientY - rect.top) / rect.height),
    ];
  };

  const handlePointerDown = (event: PointerEvent<SVGSVGElement>) => {
    if (event.button !== 0) return;
    const point = normalizedPoint(event);
    if (!point) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    setDragOrigin(point);
    setDragCurrent(point);
  };

  const handlePointerMove = (event: PointerEvent<SVGSVGElement>) => {
    if (!dragOrigin) return;
    const point = normalizedPoint(event);
    if (point) {
      setDragCurrent(point);
    }
  };

  const handlePointerUp = (event: PointerEvent<SVGSVGElement>) => {
    if (!dragOrigin || !dragCurrent) {
      setDragOrigin(null);
      setDragCurrent(null);
      return;
    }
    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId);
    }
    const [x, y, w, h] = buildNormalizedMaskRegion(dragOrigin, dragCurrent);
    setDragOrigin(null);
    setDragCurrent(null);
    if (w >= MIN_REGION_SIZE && h >= MIN_REGION_SIZE && x + w <= 1 && y + h <= 1) {
      onAddRegion([x, y, w, h]);
    }
  };

  const draftRect: NormalizedMaskRegion | null =
    dragOrigin && dragCurrent
      ? [
          Math.min(dragOrigin[0], dragCurrent[0]),
          Math.min(dragOrigin[1], dragCurrent[1]),
          Math.abs(dragCurrent[0] - dragOrigin[0]),
          Math.abs(dragCurrent[1] - dragOrigin[1]),
        ]
      : null;

  if (!frameDataUrl) {
    return (
      <Card variant="muted" padding={6}>
        <Center style={canvasStyles.emptyCenter}>
          <EmptyState
            title="No Source Media loaded"
            description="Select a video file in the Source panel and probe it to extract an editable frame for Mask Regions."
            icon={<Icon icon={FilmIcon} size="lg" color="secondary" />}
          />
        </Center>
      </Card>
    );
  }

  return (
    <VStack gap={2}>
      <Card padding={0} style={canvasStyles.viewportCard}>
        <Stack direction="vertical" style={canvasStyles.mediaStage}>
          <img
            src={frameDataUrl}
            alt="Extracted Source Media frame"
            style={canvasStyles.frameImage}
          />
          <svg
            ref={svgRef}
            viewBox="0 0 1 1"
            preserveAspectRatio="none"
            style={canvasStyles.overlaySvg}
            onPointerDown={handlePointerDown}
            onPointerMove={handlePointerMove}
            onPointerUp={handlePointerUp}
            onPointerCancel={handlePointerUp}
          >
            {maskRegions.map(([x, y, w, h], index) => {
              const isSelected = selectedRegionIndex === index;
              return (
                <rect
                  key={`${index}-${x}-${y}-${w}-${h}`}
                  x={x}
                  y={y}
                  width={w}
                  height={h}
                  vectorEffect="non-scaling-stroke"
                  fill="var(--color-accent-primary)"
                  fillOpacity={isSelected ? 0.28 : 0.16}
                  stroke={
                    isSelected
                      ? "var(--color-status-warning)"
                      : "var(--color-accent-primary)"
                  }
                  strokeWidth={isSelected ? 3 : 2}
                  onClick={(e) => {
                    e.stopPropagation();
                    onSelectRegion(index);
                  }}
                />
              );
            })}
            {draftRect && (
              <rect
                x={draftRect[0]}
                y={draftRect[1]}
                width={draftRect[2]}
                height={draftRect[3]}
                vectorEffect="non-scaling-stroke"
                fill="var(--color-status-warning)"
                fillOpacity={0.2}
                stroke="var(--color-status-warning)"
                strokeDasharray="4 2"
                strokeWidth={2}
              />
            )}
          </svg>
        </Stack>
      </Card>
      <Text type="supporting" color="secondary">
        Drag across the video frame to add a normalized Mask Region [x, y, w, h] for LaMa watermark removal.
      </Text>
    </VStack>
  );
}

interface SplitCompareCanvasProps {
  frames: PreviewFramePair[];
  frameIndex: number;
  splitPercent: number;
  onFrameIndexChange: (index: number) => void;
  onSplitPercentChange: (percent: number) => void;
}

export function SplitCompareCanvas({
  frames,
  frameIndex,
  splitPercent,
  onFrameIndexChange,
  onSplitPercentChange,
}: SplitCompareCanvasProps) {
  const current = frames[Math.min(frameIndex, Math.max(0, frames.length - 1))];

  if (!current) {
    return (
      <Card variant="muted" padding={6}>
        <Center style={canvasStyles.emptyCenter}>
          <EmptyState
            title="No Preview Sample generated"
            description="Add at least one Mask Region and run a 1-5s Preview Sample to compare Before and After frames with the split wipe."
            icon={<Icon icon={FilmIcon} size="lg" color="secondary" />}
          />
        </Center>
      </Card>
    );
  }

  const afterClipStyle: CSSProperties = {
    ...canvasStyles.afterLayer,
    clipPath: `inset(0 ${100 - splitPercent}% 0 0)`,
  };
  const dividerX = splitPercent / 100;

  return (
    <VStack gap={3}>
      <HStack hAlign="between" vAlign="center">
        <HStack gap={2} vAlign="center">
          <Badge label="After (LaMa)" variant="info" />
          <Badge label="Before (Source)" variant="neutral" />
        </HStack>
        <Text type="supporting" color="secondary">
          Frame at {formatDurationMs(current.timestamp_ms)} ({frameIndex + 1} /{" "}
          {frames.length})
        </Text>
      </HStack>

      <Card padding={0} style={canvasStyles.viewportCard}>
        <Stack direction="vertical" style={canvasStyles.mediaStage}>
          <img
            src={current.before_data_url}
            alt="Before restoration frame"
            style={canvasStyles.frameImage}
          />
          <img
            src={current.after_data_url}
            alt="After LaMa restoration frame"
            style={afterClipStyle}
          />
          <svg
            viewBox="0 0 1 1"
            preserveAspectRatio="none"
            style={canvasStyles.splitGuideSvg}
          >
            <line
              x1={dividerX}
              y1={0}
              x2={dividerX}
              y2={1}
              vectorEffect="non-scaling-stroke"
              stroke="var(--color-accent-primary)"
              strokeWidth={2}
            />
          </svg>
        </Stack>
      </Card>

      <Slider
        label="Split wipe position (After / Before)"
        value={splitPercent}
        min={0}
        max={100}
        step={1}
        valueDisplay="text"
        formatValue={(val) => `${val}% After`}
        onChange={(val: number | [number, number]) => {
          if (typeof val === "number") {
            onSplitPercentChange(val);
          }
        }}
      />

      {frames.length > 1 && (
        <Slider
          label="Preview sample frame"
          value={frameIndex}
          min={0}
          max={frames.length - 1}
          step={1}
          valueDisplay="text"
          formatValue={(idx) =>
            frames[idx] ? formatDurationMs(frames[idx].timestamp_ms) : `${idx}`
          }
          onChange={(val: number | [number, number]) => {
            if (typeof val === "number") {
              onFrameIndexChange(val);
            }
          }}
        />
      )}
    </VStack>
  );
}
