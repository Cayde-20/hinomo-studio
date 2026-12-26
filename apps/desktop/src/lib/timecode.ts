export function clampTimecode(ms: number, durationMs = Number.MAX_SAFE_INTEGER): number {
  return Math.max(0, Math.min(Math.round(ms), Math.floor(durationMs)));
}

export function parseTimecode(value: string, durationMs?: number): number | null {
  const match = /^(?:(\d+):)?(\d{1,2}):([0-5]\d)(?:\.(\d{1,3}))?$/.exec(value.trim());
  if (!match || Number(match[2]) >= 60) return null;
  const seconds = (Number(match[1] ?? 0) * 60 + Number(match[2])) * 60 + Number(match[3]);
  const ms = seconds * 1000 + Number((match[4] ?? "").padEnd(3, "0"));
  return Number.isSafeInteger(ms) ? clampTimecode(ms, durationMs) : null;
}

export function clipTime(value: string, durationMs: number): number | null {
  const ms = parseTimecode(value);
  return ms !== null && durationMs > 0 && ms <= durationMs ? ms : null;
}

export function formatTimecode(ms: number): string {
  const value = clampTimecode(ms);
  const hours = Math.floor(value / 3600000);
  const minutes = Math.floor(value / 60000) % 60;
  const seconds = Math.floor(value / 1000) % 60;
  const pad = (n: number) => String(n).padStart(2, "0");
  const fraction = value % 1000 ? "." + String(value % 1000).padStart(3, "0") : "";
  return (hours ? pad(hours) + ":" : "") + pad(minutes) + ":" + pad(seconds) + fraction;
}
