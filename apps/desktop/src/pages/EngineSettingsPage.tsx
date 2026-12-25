import { useMemo, useState, type CSSProperties } from "react";
import { Badge } from "@astryxdesign/core/Badge";
import { Banner } from "@astryxdesign/core/Banner";
import { Button } from "@astryxdesign/core/Button";
import { CheckboxInput } from "@astryxdesign/core/CheckboxInput";
import { Dialog, DialogHeader } from "@astryxdesign/core/Dialog";
import { Divider } from "@astryxdesign/core/Divider";
import { useMediaQuery } from "@astryxdesign/core/hooks";
import { Icon } from "@astryxdesign/core/Icon";
import {
  HStack,
  Layout,
  LayoutContent,
  LayoutPanel,
  StackItem,
  VStack,
} from "@astryxdesign/core/Layout";
import { List, ListItem } from "@astryxdesign/core/List";
import { ProgressBar } from "@astryxdesign/core/ProgressBar";
import { Heading, Text } from "@astryxdesign/core/Text";
import { TextInput } from "@astryxdesign/core/TextInput";
import { useToast } from "@astryxdesign/core/Toast";
import { Toolbar } from "@astryxdesign/core/Toolbar";
import { rtlStyles } from "@astryxdesign/core/utils";
import {
  ArrowDownTrayIcon,
  ArrowLeftIcon,
  ArrowPathIcon,
  ArrowsPointingOutIcon,
  ChevronRightIcon,
  CpuChipIcon,
  FolderOpenIcon,
  MicrophoneIcon,
  SparklesIcon,
  Squares2X2Icon,
  TrashIcon,
} from "@heroicons/react/24/outline";
import {
  formatBytes,
  installEngine,
  isTauriRuntime,
  pickDirectory,
  registerByobEngine,
  stageLabel,
  uninstallEngine,
} from "../lib/tauriBridge";
import type {
  EngineCatalogItem,
  EngineInstallProgressEvent,
  Stage,
} from "../lib/types";

const fillViewport: CSSProperties = {
  minHeight: "100%",
};
const rowPadding: CSSProperties = {
  paddingBlock: "var(--spacing-4)",
};
const sideNavPadding: CSSProperties = {
  paddingBlock: "var(--spacing-4)",
  paddingInline: "var(--spacing-3)",
};
const sideNavHeading: CSSProperties = {
  marginInline: "var(--spacing-4)",
};

type CategoryKey = "all" | Stage;

const CATEGORY_ITEMS: { key: CategoryKey; label: string; icon: typeof CpuChipIcon }[] = [
  { key: "all", label: "All Engines", icon: Squares2X2Icon },
  { key: "watermark_removal", label: "Watermark Removal", icon: SparklesIcon },
  { key: "mosaic_restoration", label: "Mosaic Restoration", icon: CpuChipIcon },
  { key: "upscaling", label: "Upscaling", icon: ArrowsPointingOutIcon },
  { key: "speech_recognition", label: "Speech Recognition", icon: MicrophoneIcon },
];

interface EngineSettingsPageProps {
  engines: EngineCatalogItem[];
  installProgress: Record<string, EngineInstallProgressEvent>;
  onRefreshEngines: () => Promise<void>;
  onAppendActivity: (message: string) => void;
}

export default function EngineSettingsPage({
  engines,
  installProgress,
  onRefreshEngines,
  onAppendActivity,
}: EngineSettingsPageProps) {
  const showToast = useToast();
  const isNarrow = useMediaQuery("(max-width: 768px)");
  const [mobileView, setMobileView] = useState<"nav" | "detail">("nav");
  const [activeCategory, setActiveCategory] = useState<CategoryKey>("all");
  const [busyEngineId, setBusyEngineId] = useState<string | null>(null);

  const [licenseDialogEngine, setLicenseDialogEngine] =
    useState<EngineCatalogItem | null>(null);
  const [licenseAccepted, setLicenseAccepted] = useState(false);

  const [expandedByobId, setExpandedByobId] = useState<string | null>(null);
  const [byobPathInput, setByobPathInput] = useState("");
  const [byobLicenseAccepted, setByobLicenseAccepted] = useState(false);

  const filteredEngines = useMemo(
    () =>
      activeCategory === "all"
        ? engines
        : engines.filter((engine) => engine.stage === activeCategory),
    [activeCategory, engines]
  );

  const activeCategoryLabel =
    CATEGORY_ITEMS.find((item) => item.key === activeCategory)?.label ??
    "All Engines";

  const installedCount = useMemo(
    () => engines.filter((engine) => engine.installed).length,
    [engines]
  );

  const handleOpenInstallDialog = (engine: EngineCatalogItem) => {
    setLicenseDialogEngine(engine);
    setLicenseAccepted(false);
  };

  const handleConfirmInstall = async () => {
    if (!licenseDialogEngine || !licenseAccepted) return;
    const target = licenseDialogEngine;
    setLicenseDialogEngine(null);
    setBusyEngineId(target.id);
    try {
      await installEngine(target.id, true);
      await onRefreshEngines();
      onAppendActivity(`Installed Engine ${target.display_name} (${target.id})`);
      showToast({
        body: `${target.display_name} installed into an isolated uv environment.`,
        uniqueID: `install-ok-${target.id}`,
      });
    } catch (error) {
      showToast({
        body: error instanceof Error ? error.message : String(error),
        type: "error",
        uniqueID: `install-err-${target.id}`,
      });
    } finally {
      setBusyEngineId(null);
    }
  };

  const handleUninstall = async (engine: EngineCatalogItem) => {
    setBusyEngineId(engine.id);
    try {
      await uninstallEngine(engine.id);
      await onRefreshEngines();
      onAppendActivity(`Removed Engine ${engine.display_name} (${engine.id})`);
      showToast({
        body: `${engine.display_name} removed.`,
        uniqueID: `uninstall-ok-${engine.id}`,
      });
    } catch (error) {
      showToast({
        body: error instanceof Error ? error.message : String(error),
        type: "error",
        uniqueID: `uninstall-err-${engine.id}`,
      });
    } finally {
      setBusyEngineId(null);
    }
  };

  const handleBrowseByobFolder = async () => {
    const picked = await pickDirectory("Select NVIDIA RTX Video SDK Folder");
    if (!picked) {
      if (!isTauriRuntime()) {
        showToast({
          body: "Folder picker requires the Tauri desktop app. Type the SDK path directly.",
          uniqueID: "byob-picker-fallback",
        });
      }
      return;
    }
    setByobPathInput(picked);
  };

  const handleRegisterByob = async (engine: EngineCatalogItem) => {
    if (!byobPathInput.trim() || !byobLicenseAccepted) {
      showToast({
        body: "Provide the local SDK directory and accept the proprietary SDK license first.",
        type: "error",
        uniqueID: "byob-validation",
      });
      return;
    }
    setBusyEngineId(engine.id);
    try {
      await registerByobEngine(engine.id, byobPathInput.trim(), true);
      await onRefreshEngines();
      setExpandedByobId(null);
      setByobPathInput("");
      setByobLicenseAccepted(false);
      onAppendActivity(`Registered BYOB SDK for ${engine.display_name}`);
      showToast({
        body: `${engine.display_name} SDK registered.`,
        uniqueID: `byob-ok-${engine.id}`,
      });
    } catch (error) {
      showToast({
        body: error instanceof Error ? error.message : String(error),
        type: "error",
        uniqueID: `byob-err-${engine.id}`,
      });
    } finally {
      setBusyEngineId(null);
    }
  };

  const navList = (
    <VStack gap={4} style={sideNavPadding}>
      <Heading level={2} accessibilityLevel={1} style={sideNavHeading}>
        Engine Catalog
      </Heading>
      <List density="spacious">
        {CATEGORY_ITEMS.map((item) => {
          const count =
            item.key === "all"
              ? engines.length
              : engines.filter((engine) => engine.stage === item.key).length;
          return (
            <ListItem
              key={item.key}
              label={item.label}
              startContent={<Icon icon={item.icon} />}
              endContent={
                isNarrow ? (
                  <Icon
                    icon={ChevronRightIcon}
                    size="sm"
                    color="secondary"
                    xstyle={rtlStyles.mirror}
                  />
                ) : (
                  <Badge label={String(count)} />
                )
              }
              isSelected={!isNarrow && activeCategory === item.key}
              aria-current={
                !isNarrow && activeCategory === item.key ? "page" : undefined
              }
              onClick={() => {
                setActiveCategory(item.key);
                setMobileView("detail");
              }}
            />
          );
        })}
      </List>
      <Divider />
      <VStack gap={2} style={sideNavHeading}>
        <Text type="supporting" color="secondary">
          Installed: {installedCount} / {engines.length} Engines
        </Text>
        <Button
          label="Refresh status"
          size="sm"
          variant="secondary"
          icon={<Icon icon={ArrowPathIcon} size="xsm" />}
          onClick={() => void onRefreshEngines()}
        />
      </VStack>
    </VStack>
  );

  if (isNarrow && mobileView === "nav") {
    return (
      <Layout
        height="fill"
        style={fillViewport}
        content={
          <LayoutContent role="main" padding={2}>
            {navList}
          </LayoutContent>
        }
      />
    );
  }

  return (
    <>
      <Layout
        height="fill"
        contentWidth={1200}
        style={fillViewport}
        start={
          isNarrow ? undefined : (
            <LayoutPanel hasDivider padding={0}>
              {navList}
            </LayoutPanel>
          )
        }
        content={
          <LayoutContent role="main" padding={4}>
            <VStack gap={4}>
              {isNarrow && (
                <Toolbar
                  label={`Back to Engine Catalog — ${activeCategoryLabel}`}
                  gap={2}
                  startContent={
                    <>
                      <Button
                        label="Back to Engine Catalog"
                        variant="ghost"
                        size="sm"
                        isIconOnly
                        icon={
                          <Icon
                            icon={ArrowLeftIcon}
                            size="sm"
                            xstyle={rtlStyles.mirror}
                          />
                        }
                        onClick={() => setMobileView("nav")}
                      />
                      <Heading level={2} accessibilityLevel={1}>
                        {activeCategoryLabel}
                      </Heading>
                    </>
                  }
                />
              )}

              {!isNarrow && (
                <HStack hAlign="between" vAlign="center">
                  <VStack gap={1}>
                    <Heading level={2}>{activeCategoryLabel}</Heading>
                    <Text type="supporting" color="secondary">
                      Each AI Engine runs in its own uv-isolated virtual
                      environment under the app data directory without modifying
                      your global Python setup.
                    </Text>
                  </VStack>
                </HStack>
              )}

              {!isTauriRuntime() && (
                <Banner
                  status="info"
                  title="Preview mode (non-Tauri runtime)"
                  description="Showing the 13 v1 catalog entries. Launch inside the Hinomo Studio desktop app to run uv installation, removal, and BYOB SDK registration."
                />
              )}

              <VStack gap={0}>
                <Divider />
                {filteredEngines.map((engine) => {
                  const isBusy = busyEngineId === engine.id;
                  const progress = installProgress[engine.id];
                  const isByobExpanded = expandedByobId === engine.id;
                  return (
                    <VStack key={engine.id} gap={0}>
                      <VStack gap={2} style={rowPadding}>
                        <HStack hAlign="between" vAlign="start" gap={4}>
                          <StackItem size="fill">
                            <VStack gap={1}>
                              <HStack gap={2} vAlign="center">
                                <Text type="body" weight="semibold">
                                  {engine.display_name}
                                </Text>
                                <Badge
                                  label={
                                    engine.installed
                                      ? "Installed"
                                      : engine.byob
                                        ? "Not registered"
                                        : engine.installable
                                          ? "Not installed"
                                          : "Planned"
                                  }
                                  variant={
                                    engine.installed ? "success" : "neutral"
                                  }
                                />
                                {engine.non_commercial && (
                                  <Badge
                                    label="Non-commercial"
                                    variant="warning"
                                  />
                                )}
                                {engine.byob && (
                                  <Badge label="BYOB" variant="info" />
                                )}
                              </HStack>
                              <Text type="supporting" color="secondary">
                                ID: {engine.id} · Stage:{" "}
                                {stageLabel(engine.stage)} · Min VRAM:{" "}
                                {engine.min_vram_mb} MB · Disk:{" "}
                                {formatBytes(engine.disk_bytes)}
                              </Text>
                              <Text type="supporting" color="secondary">
                                License: {engine.license}
                              </Text>
                              {engine.byob_path && (
                                <Text type="supporting" color="secondary">
                                  SDK Path: {engine.byob_path}
                                </Text>
                              )}
                            </VStack>
                          </StackItem>

                          <HStack gap={2} vAlign="center">
                            {engine.byob ? (
                              <>
                                <Button
                                  label={
                                    engine.installed
                                      ? "Change SDK"
                                      : "Register SDK"
                                  }
                                  size="sm"
                                  variant="secondary"
                                  isDisabled={isBusy}
                                  onClick={() => {
                                    setExpandedByobId(
                                      isByobExpanded ? null : engine.id
                                    );
                                    setByobPathInput(engine.byob_path ?? "");
                                    setByobLicenseAccepted(false);
                                  }}
                                />
                                {engine.installed && (
                                  <Button
                                    label="Remove"
                                    size="sm"
                                    variant="destructive"
                                    isLoading={isBusy}
                                    icon={<Icon icon={TrashIcon} size="xsm" />}
                                    onClick={() => handleUninstall(engine)}
                                  />
                                )}
                              </>
                            ) : engine.installed ? (
                              <Button
                                label="Uninstall"
                                size="sm"
                                variant="destructive"
                                isLoading={isBusy}
                                icon={<Icon icon={TrashIcon} size="xsm" />}
                                onClick={() => handleUninstall(engine)}
                              />
                            ) : engine.installable ? (
                              <Button
                                label="Install"
                                size="sm"
                                variant="primary"
                                isLoading={isBusy}
                                icon={
                                  <Icon icon={ArrowDownTrayIcon} size="xsm" />
                                }
                                onClick={() => handleOpenInstallDialog(engine)}
                              />
                            ) : (
                              <Button
                                label="Adapter Pending"
                                size="sm"
                                variant="secondary"
                                isDisabled
                                tooltip="Engine adapter scheduled for a later milestone"
                              />
                            )}
                          </HStack>
                        </HStack>

                        {isBusy && progress && (
                          <VStack gap={1}>
                            <ProgressBar
                              label={`Installing ${engine.display_name}`}
                              isIndeterminate
                              isLabelHidden
                            />
                            <Text type="supporting" color="secondary">
                              {progress.phase}: {progress.message}
                            </Text>
                          </VStack>
                        )}

                        {engine.byob && isByobExpanded && (
                          <VStack gap={3}>
                            <HStack gap={2} vAlign="end">
                              <StackItem size="fill">
                                <TextInput
                                  label="Local NVIDIA RTX Video SDK folder"
                                  value={byobPathInput}
                                  onChange={setByobPathInput}
                                  placeholder="Path to your downloaded SDK folder"
                                  size="sm"
                                />
                              </StackItem>
                              <Button
                                label="Browse"
                                size="sm"
                                variant="secondary"
                                icon={<Icon icon={FolderOpenIcon} size="xsm" />}
                                onClick={handleBrowseByobFolder}
                              />
                            </HStack>
                            <CheckboxInput
                              label={`I accept the ${engine.license} terms for local BYOB use`}
                              value={byobLicenseAccepted}
                              onChange={setByobLicenseAccepted}
                            />
                            <HStack gap={2}>
                              <Button
                                label="Confirm Registration"
                                size="sm"
                                variant="primary"
                                isLoading={isBusy}
                                isDisabled={
                                  !byobLicenseAccepted || !byobPathInput.trim()
                                }
                                onClick={() => handleRegisterByob(engine)}
                              />
                              <Button
                                label="Cancel"
                                size="sm"
                                variant="ghost"
                                onClick={() => setExpandedByobId(null)}
                              />
                            </HStack>
                          </VStack>
                        )}
                      </VStack>
                      <Divider />
                    </VStack>
                  );
                })}
              </VStack>
            </VStack>
          </LayoutContent>
        }
      />

      <Dialog
        isOpen={licenseDialogEngine !== null}
        onOpenChange={(open) => {
          if (!open) setLicenseDialogEngine(null);
        }}
        purpose="form"
        padding={4}
      >
        {licenseDialogEngine && (
          <VStack gap={4}>
            <DialogHeader
              title={`Install ${licenseDialogEngine.display_name}`}
              subtitle={`Engine ID: ${licenseDialogEngine.id}`}
              onOpenChange={(open) => {
                if (!open) setLicenseDialogEngine(null);
              }}
            />
            <VStack gap={2}>
              <Text type="body">
                License: {licenseDialogEngine.license}
              </Text>
              <Text type="supporting" color="secondary">
                Minimum VRAM: {licenseDialogEngine.min_vram_mb} MB. Dependencies
                will be provisioned into an isolated uv Python environment.
              </Text>
              {licenseDialogEngine.non_commercial && (
                <Banner
                  status="warning"
                  title="Non-commercial license"
                  description="This Engine carries a non-commercial license restriction. Verify your usage complies before installing."
                />
              )}
              <CheckboxInput
                label={`I accept the ${licenseDialogEngine.license} license terms`}
                value={licenseAccepted}
                onChange={setLicenseAccepted}
              />
            </VStack>
            <HStack hAlign="end" gap={2}>
              <Button
                label="Cancel"
                variant="ghost"
                onClick={() => setLicenseDialogEngine(null)}
              />
              <Button
                label="Install Engine"
                variant="primary"
                isDisabled={!licenseAccepted}
                onClick={handleConfirmInstall}
              />
            </HStack>
          </VStack>
        )}
      </Dialog>
    </>
  );
}
