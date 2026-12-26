import { useCallback, useEffect, useState } from "react";
import { AppShell } from "@astryxdesign/core/AppShell";
import { Button } from "@astryxdesign/core/Button";
import { Banner } from "@astryxdesign/core/Banner";
import { Text } from "@astryxdesign/core/Text";
import { VStack } from "@astryxdesign/core/Layout";
import { translate, type MessageKey } from "./lib/i18n";
import { LanguageContext } from "./lib/language";
import { readPreferences, updatePreferences } from "./lib/preferences";
import { createPowerCountdown } from "./lib/powerCountdown";
import { cancelPowerAction, onPowerCountdown, schedulePowerAction } from "./lib/tauriBridge";
import type { PowerCountdownEvent } from "./lib/types";
import { Icon } from "@astryxdesign/core/Icon";
import { HStack } from "@astryxdesign/core/Layout";
import { TopNav, TopNavHeading, TopNavItem } from "@astryxdesign/core/TopNav";
import {
  Cog6ToothIcon,
  FilmIcon,
  ShieldCheckIcon,
  WrenchScrewdriverIcon,
} from "@heroicons/react/24/outline";
import { applyJobProgressEvent, mergeJobSummary } from "./lib/jobState";
import {
  isTauriRuntime,
  listEngines,
  listJobs,
  listTermDictionaries,
  listTranslationProfiles,
  subscribeInstallProgress,
  subscribeJobProgress,
} from "./lib/tauriBridge";
import type {
  EngineCatalogItem,
  EngineInstallProgressEvent,
  JobSummary,
  TermDictionary,
  TranslationProfileView,
} from "./lib/types";
import EngineSettingsPage from "./pages/EngineSettingsPage";
import HelpPage from "./pages/HelpPage";
import WorkbenchPage from "./pages/WorkbenchPage";

type AppRoute = "workbench" | "engines" | "help";

export default function App() {
  const [language, setLanguage] = useState(() => readPreferences().language);
  const [countdown, setCountdown] = useState<PowerCountdownEvent | null>(null);
  const [powerEventsReady, setPowerEventsReady] = useState(false);
  const [power] = useState(() => createPowerCountdown(schedulePowerAction, cancelPowerAction, setCountdown));
  const [cancelError, setCancelError] = useState("");
  const [languageError, setLanguageError] = useState(false);
  const t = (key: MessageKey) => translate(language, key);

  useEffect(() => {
    document.documentElement.lang = language;
  }, [language]);

  useEffect(() => {
    let active = true;
    const subscription = onPowerCountdown((event) => {
      if (!active) return;
      setCancelError(event.message ?? "");
      power.receive(event);
    }).then((unlisten) => {
      if (active) setPowerEventsReady(true);
      return unlisten;
    }).catch((error) => {
      if (active) {
        setPowerEventsReady(false);
        setCancelError(String(error));
      }
      return () => {};
    });
    return () => {
      active = false;
      void subscription.then((unlisten) => unlisten());
    };
  }, [power]);

  const cancelCountdown = async () => {
    try {
      await power.cancel();
      setCancelError("");
    } catch (error) {
      setCancelError(String(error));
    }
  };

  const [route, setRoute] = useState<AppRoute>("workbench");
  const [engines, setEngines] = useState<EngineCatalogItem[]>([]);
  const [jobs, setJobs] = useState<JobSummary[]>([]);
  const [translationProfiles, setTranslationProfiles] = useState<TranslationProfileView[]>([]);
  const [termDictionaries, setTermDictionaries] = useState<TermDictionary[]>([]);
  const [privateMode, setPrivateMode] = useState(false);
  const [installProgress, setInstallProgress] = useState<
    Record<string, EngineInstallProgressEvent>
  >({});
  const [activityLog, setActivityLog] = useState<string[]>([]);

  const appendActivity = useCallback((message: string) => {
    const timestamp = new Date().toLocaleTimeString();
    setActivityLog((prev) => [`[${timestamp}] ${message}`, ...prev].slice(0, 60));
  }, []);

  const refreshEngines = useCallback(async () => {
    const items = await listEngines();
    setEngines(items);
  }, []);

  const refreshJobs = useCallback(async () => {
    const items = await listJobs();
    setJobs(items);
  }, []);

  const refreshProfiles = useCallback(async () => {
    const items = await listTranslationProfiles();
    setTranslationProfiles(items);
  }, []);

  const refreshDictionaries = useCallback(async () => {
    const items = await listTermDictionaries();
    setTermDictionaries(items);
  }, []);

  useEffect(() => {
    void refreshEngines();
    void refreshJobs();
    void refreshProfiles();
    void refreshDictionaries();
  }, [refreshEngines, refreshJobs, refreshProfiles, refreshDictionaries]);

  useEffect(() => {
    let active = true;
    let unlistenInstall: (() => void) | undefined;
    let unlistenJob: (() => void) | undefined;

    void subscribeInstallProgress((event) => {
      if (!active) return;
      setInstallProgress((prev) => ({ ...prev, [event.engine_id]: event }));
      appendActivity(`Engine ${event.engine_id} [${event.phase}]: ${event.message}`);
    }).then((unlisten) => {
      if (active) {
        unlistenInstall = unlisten;
      } else {
        unlisten();
      }
    });

    void subscribeJobProgress((event) => {
      if (!active) return;
      setJobs((prev) => applyJobProgressEvent(prev, event));
      if (event.state !== "running") {
        appendActivity(`Job ${event.job_id} finished with state: ${event.state}`);
      }
    }).then((unlisten) => {
      if (active) {
        unlistenJob = unlisten;
      } else {
        unlisten();
      }
    });

    return () => {
      active = false;
      unlistenInstall?.();
      unlistenJob?.();
    };
  }, [appendActivity]);

  const handleJobSubmitted = useCallback(
    (summary: JobSummary) => {
      setJobs((prev) => mergeJobSummary(prev, summary));
      appendActivity(
        summary.private_mode
          ? `Submitted Job ${summary.id} (Private Mode)`
          : `Submitted Job ${summary.id}`,
      );
    },
    [appendActivity],
  );

  const handleJobResumed = useCallback(
    (summary: JobSummary) => {
      setJobs((prev) => mergeJobSummary(prev, summary));
      appendActivity(`Resumed Job ${summary.id} from saved Checkpoint`);
    },
    [appendActivity],
  );

  return (
    <LanguageContext.Provider value={t}>
      <AppShell
        height="fill"
        contentPadding={0}
        topNav={
          <TopNav
            heading={
              <TopNavHeading
                logo={<Icon icon={FilmIcon} size="md" />}
                heading="Hinomo Studio"
                subheading={t("offline")}
              />
            }
            startContent={
              <>
                <TopNavItem
                  label={t("workbench")}
                  icon={<Icon icon={WrenchScrewdriverIcon} size="sm" />}
                  isSelected={route === "workbench"}
                  onClick={() => setRoute("workbench")}
                />
                <TopNavItem
                  label={t("engines")}
                  icon={<Icon icon={Cog6ToothIcon} size="sm" />}
                  isSelected={route === "engines"}
                  onClick={() => setRoute("engines")}
                />
                <TopNavItem
                  label={t("help")}
                  isSelected={route === "help"}
                  onClick={() => setRoute("help")}
                />
              </>
            }
            endContent={
              <HStack gap={2} vAlign="center">
                {privateMode && (
                  <HStack gap={1} vAlign="center">
                    <Icon icon={ShieldCheckIcon} size="sm" />
                    <Text>{t("private")}</Text>
                  </HStack>
                )}
                <Text>{t(isTauriRuntime() ? "desktop" : "browser")}</Text>
                {(["en", "ko", "zh-CN"] as const).map((value, index) => (
                  <Button
                    key={value}
                    size="sm"
                    variant={language === value ? "secondary" : "ghost"}
                    label={["EN", "한국어", "中文"][index]}
                    onClick={() => {
                      setLanguage(value);
                      try {
                        updatePreferences({ language: value });
                        setLanguageError(false);
                      } catch {
                        setLanguageError(true);
                      }
                    }}
                  />
                ))}
              </HStack>
            }
          />
        }
      >
        <VStack height="100%" gap={0}>
          {cancelError && !countdown && (
            <Banner status="warning" title={t("unsupported")} description={cancelError} />
          )}
          {languageError && <Banner status="warning" title={t("storageError")} />}
          {countdown && (
            <Banner
              status="warning"
              title={t(countdown.action) + " · " + countdown.remaining_seconds + " " + t("seconds")}
              description={cancelError || countdown.message || undefined}
              endContent={<Button label={t("cancel")} onClick={cancelCountdown} />}
            />
          )}
          <VStack
            height="100%"
            style={{ minHeight: 0, display: route === "workbench" ? undefined : "none" }}
          >
            <WorkbenchPage
              isVisible={route === "workbench"}
              engines={engines}
              jobs={jobs}
              translationProfiles={translationProfiles}
              termDictionaries={termDictionaries}
              privateMode={privateMode}
              powerEventsReady={powerEventsReady}
              onSchedulePower={power.schedule}
              activityLog={activityLog}
              onPrivateModeChange={setPrivateMode}
              onJobSubmitted={handleJobSubmitted}
              onJobResumed={handleJobResumed}
              onRefreshJobs={refreshJobs}
              onOpenEngineSettings={() => setRoute("engines")}
              onAppendActivity={appendActivity}
            />
          </VStack>
          {route === "help" && <HelpPage />}
          {route === "engines" && (
            <EngineSettingsPage
              engines={engines}
              translationProfiles={translationProfiles}
              termDictionaries={termDictionaries}
              installProgress={installProgress}
              onRefreshEngines={refreshEngines}
              onRefreshProfiles={refreshProfiles}
              onRefreshDictionaries={refreshDictionaries}
              onAppendActivity={appendActivity}
            />
          )}
        </VStack>
      </AppShell>
    </LanguageContext.Provider>
  );
}
