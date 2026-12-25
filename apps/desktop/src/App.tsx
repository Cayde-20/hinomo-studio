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
import {
  isTauriRuntime,
  listEngines,
  listJobs,
  subscribeInstallProgress,
  subscribeJobProgress,
} from "./lib/tauriBridge";
import type {
  EngineCatalogItem,
  EngineInstallProgressEvent,
  JobSummary,
} from "./lib/types";
import EngineSettingsPage from "./pages/EngineSettingsPage";
import WorkbenchPage from "./pages/WorkbenchPage";

type AppRoute = "workbench" | "engines";

const TERMINAL_JOB_STATES = new Set(["completed", "failed", "cancelled"]);

export default function App() {
  const [route, setRoute] = useState<AppRoute>("workbench");
  const [engines, setEngines] = useState<EngineCatalogItem[]>([]);
  const [jobs, setJobs] = useState<JobSummary[]>([]);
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

  useEffect(() => {
    void refreshEngines();
    void refreshJobs();
  }, [refreshEngines, refreshJobs]);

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
      setJobs((prev) => {
        const exists = prev.some((job) => job.id === event.job_id);
        if (!exists) {
          return [
            {
              id: event.job_id,
              source_media: event.private_mode ? "[private]" : "",
              output_directory: "",
              state: event.state,
              phase: event.phase,
              completed: event.completed,
              total: event.total,
              message: event.message,
              outputs: event.outputs,
              private_mode: event.private_mode,
              codec: null,
              failure: event.failure,
            },
            ...prev,
          ];
        }
        return prev.map((job) => {
          if (job.id !== event.job_id) return job;
          if (
            TERMINAL_JOB_STATES.has(job.state) &&
            event.state === "running"
          ) {
            return job;
          }
          return {
            ...job,
            state: event.state,
            phase: event.phase,
            completed: event.completed,
            total: event.total,
            message: event.message,
            outputs: event.outputs.length > 0 ? event.outputs : job.outputs,
            failure: event.failure ?? job.failure,
          };
        });
      });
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
      setJobs((prev) => [summary, ...prev.filter((item) => item.id !== summary.id)]);
      appendActivity(
        summary.private_mode
          ? `Submitted Job ${summary.id} (Private Mode)`
          : `Submitted Job ${summary.id}`
      );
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
          privateMode={privateMode}
          activityLog={activityLog}
          onPrivateModeChange={setPrivateMode}
          onJobSubmitted={handleJobSubmitted}
          onRefreshJobs={refreshJobs}
          onOpenEngineSettings={() => setRoute("engines")}
          onAppendActivity={appendActivity}
        />
      ) : (
        <EngineSettingsPage
          engines={engines}
          installProgress={installProgress}
          onRefreshEngines={refreshEngines}
          onAppendActivity={appendActivity}
        />
      )}
    </AppShell>
  );
}
