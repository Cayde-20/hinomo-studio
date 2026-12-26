import type { PowerCountdownEvent, PowerActionStatusResponse, SchedulePowerActionInput } from "./types.ts";

export function createPowerCountdown(
  schedule: (input: SchedulePowerActionInput) => Promise<PowerActionStatusResponse>,
  cancel: () => Promise<boolean>,
  display: (event: PowerCountdownEvent | null) => void,
) {
  let revision = 0;
  const update = (event: PowerCountdownEvent | null) => {
    revision++;
    display(event);
  };

  return {
    receive(event: PowerCountdownEvent) {
      if (event.status === "skipped" && !event.message) return;
      update(event.status === "countdown" ? event : null);
    },
    async schedule(ready: boolean, input: SchedulePowerActionInput) {
      if (!ready || input.action === "none") return false;
      const before = revision;
      const result = await schedule(input);
      // A tick or terminal event can arrive before the IPC response.
      if (result.scheduled && revision === before) {
        update({
          action: result.action,
          remaining_seconds: input.grace_seconds ?? 60,
          status: "countdown",
          message: null,
        });
      }
      return result.scheduled;
    },
    async cancel() {
      const before = revision;
      const cancelled = await cancel();
      if (cancelled || before === revision) update(null);
    },
  };
}
