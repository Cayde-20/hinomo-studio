export interface RemoteApproval {
  profileId: string;
  origin: string;
  source: string;
  id: string;
}

export function httpsOrigin(url: string): string | null {
  try {
    const parsed = new URL(url);
    return parsed.protocol === "https:" && !parsed.username && !parsed.password ? parsed.origin : null;
  } catch {
    return null;
  }
}

export function approvedFor(approval: RemoteApproval | null, profileId: string, origin: string | null, paths: string[]) {
  return approval && paths.length === 1 && paths[0] === approval.source &&
    approval.profileId === profileId && approval.origin === origin ? approval : null;
}
