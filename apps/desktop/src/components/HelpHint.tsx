import { InfoTip } from "@astryxdesign/core/InfoTip";
import type { MessageKey } from "../lib/i18n";
import { useTranslation } from "../lib/language";

export function HelpHint({ topic }: { topic: MessageKey }) {
  const t = useTranslation();
  return <InfoTip label={t(topic)} content={t(topic)} />;
}
