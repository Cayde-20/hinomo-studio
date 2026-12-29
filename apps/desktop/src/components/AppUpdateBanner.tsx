import { Banner } from "@astryxdesign/core/Banner";
import { Button } from "@astryxdesign/core/Button";
import { HStack, VStack } from "@astryxdesign/core/Layout";
import { Text } from "@astryxdesign/core/Text";
import { useToast } from "@astryxdesign/core/Toast";
import { appVersionLabel, shouldShowAppUpdateBanner } from "../lib/appUpdate";
import { useTranslation } from "../lib/language";
import { PortableUpdate, type PortableControl } from "./PortableUpdate";
import type { AppUpdate } from "../lib/types";

interface AppUpdateBannerProps {
  update: AppUpdate | null;
  onDismiss: (latestTag: string) => Promise<void>;
  busy: boolean;
  portable: PortableControl;
}

export function AppUpdateBanner({ update, onDismiss, busy, portable }: AppUpdateBannerProps) {
  const t = useTranslation();
  const showToast = useToast();
  if (portable.recovery) {
    return <Banner container="section" status="error" title={t("portableRecoveryTitle")} description={t("portable_recovery")} />;
  }
  if (!shouldShowAppUpdateBanner(update)) return null;

  const showError = (error: unknown) => showToast({ body: String(error), uniqueID: "app-update-error" });
  return (
    <Banner
      container="section"
      status="info"
      title={t("appUpdateAvailable").replace("{version}", appVersionLabel(update.latest_version))}
      description={
        <VStack gap={1} style={{ overflowWrap: "anywhere" }}>
          <Text type="supporting">
            {t("appCurrentVersion").replace("{version}", appVersionLabel(update.current_version))}
          </Text>
          {update.summary && <Text type="supporting">{update.summary}</Text>}
        </VStack>
      }
      endContent={
        <HStack gap={2} wrap="wrap">
          <PortableUpdate control={portable} />
          <Button size="sm" variant="ghost" label={t("dismissAppUpdate")} isDisabled={busy}
            onClick={() => void onDismiss(update.latest_tag).catch(showError)} />
        </HStack>
      }
    />
  );
}
