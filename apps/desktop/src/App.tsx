import { useCallback, useEffect, useState } from "react";
import { AppShell } from "@astryxdesign/core/AppShell";
import { Badge } from "@astryxdesign/core/Badge";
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
import WorkbenchPage from "./pages/WorkbenchPage";

type AppRoute = "workbench" | "engines";

export default function App() {
  const [route, setRoute] = useState<AppRoute>("workbench");
  const [engines, setEngines] = useState<EngineCatalogItem[]>([]);
  const [jobs, setJobs] = useState<JobSummary[]>([]);
  const [translationProfiles, setTranslationProfiles] = useState<
    TranslationProfileView[]
  >([]);
  const [termDictionaries, setTermDictionaries] = useState<TermDictionary[]>(
    []
  );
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
      appendActivity(
        `Engine ${event.engine_id} [${event.phase}]: ${event.message}`
      );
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
          : `Submitted Job ${summary.id}`
      );
    },
    [appendActivity]
  );

  const handleJobResumed = useCallback(
    (summary: JobSummary) => {
      setJobs((prev) => mergeJobSummary(prev, summary));
      appendActivity(`Resumed Job ${summary.id} from saved Checkpoint`);
    },
    [appendActivity]
  );

  return (
    <AppShell
      height="fill"
      contentPadding={0}
      topNav={
        <TopNav
          heading={
            <TopNavHeading
              logo={<Icon icon={FilmIcon} size="md" />}
              heading="Hinomo Studio"
              subheading="Offline Video Restoration"
            />
          }
          startContent={
            <>
              <TopNavItem
                label="Workbench"
                icon={<Icon icon={WrenchScrewdriverIcon} size="sm" />}
                isSelected={route === "workbench"}
                onClick={() => setRoute("workbench")}
              />
              <TopNavItem
                label="Engine Settings"
                icon={<Icon icon={Cog6ToothIcon} size="sm" />}
                isSelected={route === "engines"}
                onClick={() => setRoute("engines")}
              />
            </>
          }
          endContent={
            <HStack gap={2} vAlign="center">
              {privateMode && (
                <HStack gap={1} vAlign="center">
                  <Icon icon={ShieldCheckIcon} size="sm" />
                  <Badge label="Private Mode" variant="purple" />
                </HStack>
              )}
              <Badge
                label={isTauriRuntime() ? "Desktop" : "Browser Preview"}
                variant={isTauriRuntime() ? "success" : "neutral"}
              />
            </HStack>
          }
        />
      }
    >
      {route === "workbench" ? (
        <WorkbenchPage
          engines={engines}
          jobs={jobs}
          translationProfiles={translationProfiles}
          termDictionaries={termDictionaries}
          privateMode={privateMode}
          activityLog={activityLog}
          onPrivateModeChange={setPrivateMode}
          onJobSubmitted={handleJobSubmitted}
          onJobResumed={handleJobResumed}
          onRefreshJobs={refreshJobs}
          onOpenEngineSettings={() => setRoute("engines")}
          onAppendActivity={appendActivity}
        />
      ) : (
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
    </AppShell>
  );
}
