import { useEffect, useState } from "react";
import { Banner } from "@astryxdesign/core/Banner";
import { Button } from "@astryxdesign/core/Button";
import { HStack, VStack } from "@astryxdesign/core/Layout";
import { Text } from "@astryxdesign/core/Text";
import { useTranslation } from "../lib/language";
import { recoveryDestination, recoveryDetails } from "../lib/privateRecovery";
import {
  discardPrivateRecoverySession,
  listRecoverablePrivateSessions,
  resumePrivateRecoverySession,
} from "../lib/tauriBridge";
import type { JobSummary, RecoverablePrivateSession } from "../lib/types";

interface Props {
  outputDirectory: string;
  sameAsSource: boolean;
  onJobResumed: (job: JobSummary) => void;
  onRefreshJobs: () => Promise<void>;
}

export function PrivateRecoveryBanner({ outputDirectory, sameAsSource, onJobResumed, onRefreshJobs }: Props) {
  const t = useTranslation();
  const destination = recoveryDestination(outputDirectory, sameAsSource);
  const folder = destination.sameAsSource ? t("recoverySourceFolder")
    : destination.outputDirectory ?? t("recoveryDefaultFolder");
  const [sessions, setSessions] = useState<RecoverablePrivateSession[]>([]);
  const [pending, setPending] = useState<string | null>(null);
  const [error, setError] = useState(false);

  useEffect(() => {
    let active = true;
    void listRecoverablePrivateSessions().then(items => {
      if (active) setSessions(items);
    }).catch(() => {
      if (active) setError(true);
    });
    return () => { active = false; };
  }, []);

  async function handleSession(session: RecoverablePrivateSession, resume: boolean) {
    const id = session.session_id;
    if (pending !== null || (resume && !session.can_resume)) return;
    setPending(id);
    setError(false);
    try {
      if (resume) {
        const job = await resumePrivateRecoverySession(id, destination.outputDirectory, destination.sameAsSource);
        onJobResumed(job);
      } else if (!await discardPrivateRecoverySession(id)) {
        setError(true);
        return;
      }
      setSessions(items => items.filter(item => item.session_id !== id));
      if (resume) await onRefreshJobs();
    } catch {
      setError(true);
    } finally {
      setPending(null);
    }
  }

  if (!sessions.length && !error) return null;
  return (
    <VStack gap={1}>
      {error && <Banner status="error" title={t("recoveryError")} />}
      {sessions.length > 0 && (
        <Banner status="warning" title={t("recoveryTitle")} collapsible={false}>
          <VStack gap={2} isScrollable maxWidth="100%" style={{ maxHeight: "25vh" }}>
            <Text>{t("recoveryDestination")} {folder}</Text>
            {sessions.map(session => (
              <HStack key={session.session_id} hAlign="between" vAlign="center" wrap="wrap" gap={2}>
                <Text>{recoveryDetails(session)}{!session.can_resume && " · " + t("recoveryBlocked")}</Text>
                <HStack gap={1}>
                  <Button label={t("recover")} variant="primary"
                    isDisabled={!session.can_resume || pending !== null}
                    onClick={() => void handleSession(session, true)} />
                  <Button label={t("discard")} variant="destructive" isDisabled={pending !== null}
                    onClick={() => void handleSession(session, false)} />
                </HStack>
              </HStack>
            ))}
          </VStack>
        </Banner>
      )}
    </VStack>
  );
}
