import type { RecoverablePrivateSession } from "./types.ts";

export function recoveryDetails(session: RecoverablePrivateSession): string {
  const { completed_parts, total_parts, total_bytes, model_label } = session;
  const progress = `${completed_parts} / ${total_parts} · ${(total_bytes / 1_000_000).toFixed(1)} MB`;
  const model = model_label?.trim();
  if (!model || !/^[\p{L}\p{N} ._()+-]+$/u.test(model)) return progress;
  if (/\.(mp4|mkv|avi|mov|webm|ts|m2ts|m4v)$/i.test(model)) return progress;
  return `${progress} · ${model}`;
}

export function recoveryDestination(outputDirectory: string | null | undefined, sameAsSource = false) {
  return { outputDirectory: sameAsSource ? null : outputDirectory?.trim() || null, sameAsSource };
}
