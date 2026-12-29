import { useEffect, useRef, useState } from "react";
import { Button } from "@astryxdesign/core/Button";
import { Text } from "@astryxdesign/core/Text";
import { useToast } from "@astryxdesign/core/Toast";
import { portableAction, portableFailure } from "../lib/appUpdate";
import { useTranslation } from "../lib/language";
import { applyPortableUpdate, confirmPortableHealth, openAppRelease, portableStatus } from "../lib/tauriBridge";
import type { AppUpdateState } from "../lib/appUpdate";
import type { PortableStatus } from "../lib/types";

export function usePortableUpdate(update: AppUpdateState | null, privateMode: boolean, busy: boolean) {
  const tag = update?.latest_tag ?? "";
  const [result, setResult] = useState<{ tag: string; status: PortableStatus } | null>(null);
  const [running, setRunning] = useState(false);
  const [blocked, setBlocked] = useState("");
  const failed = useRef<AppUpdateState | null>(null);
  const confirmed = useRef(false);
  useEffect(() => {
    if (confirmed.current) return;
    confirmed.current = true;
    void confirmPortableHealth().catch(() => setResult({ tag, status: "recovery" }));
  }, []);
  useEffect(() => {
    if (!tag || failed.current === update || running || blocked === tag || privateMode || update?.sessionOnly || busy) return;
    let active = true;
    setResult(null);
    void portableStatus(tag).then(() => {
      if (active) setResult({ tag, status: "ready" });
    }).catch(error => {
      if (active) setResult({ tag, status: portableFailure(error) });
    });
    return () => { active = false; };
  }, [update, tag, privateMode, busy, running, blocked]);

  const apply = async () => {
    if (!tag || privateMode || busy || running || blocked === tag) return;
    setRunning(true);
    setResult({ tag, status: "downloading" });
    try {
      await applyPortableUpdate(tag, status => setResult({ tag, status }));
    } catch (error) {
      failed.current = update;
      const status = portableFailure(error);
      if (status === "security") setBlocked(tag);
      setResult({ tag, status });
      setRunning(false);
    }
  };
  const status: PortableStatus | null = blocked === tag && tag ? "security"
    : privateMode || update?.sessionOnly ? "private"
    : busy && !running ? "busy" : result?.tag === tag ? result.status : null;
  return { status, tag, running, apply };
}

export type PortableControl = ReturnType<typeof usePortableUpdate>;

export function PortableUpdate({ control }: { control: PortableControl }) {
  const t = useTranslation();
  const toast = useToast();
  const { tag, status, apply } = control;
  const action = portableAction(status);
  return (
    <>
      {status && status !== "ready" && status !== "manual" &&
        <Text type="supporting">{t(`portable_${status}`)}</Text>}
      {action === "apply" && <Button size="sm" label={t("updateNow")} onClick={apply} />}
      {action === "release" && <Button size="sm" variant="secondary" label={t("openDownload")}
        onClick={() => void openAppRelease(tag).catch(error => toast({ body: String(error) }))} />}
    </>
  );
}
