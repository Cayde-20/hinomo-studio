import type { JobProgressEvent, JobSummary } from "./types.ts";

export const TERMINAL_JOB_STATES = new Set([
  "completed",
  "failed",
  "cancelled",
  "interrupted",
]);

type Queue = { ids: string[]; failed: boolean };

export function trackQueue(prev: Queue | null, ids: string[], failed = false): Queue | null {
  if (!ids.length && !prev) return null;
  return { ids: [...new Set([...(prev?.ids ?? []), ...ids])], failed: failed || Boolean(prev?.failed) };
}

const INITIAL_RUNNING_PHASES = new Set(["queued", "resuming"]);

export function canOpenJobOutput(job: Pick<JobSummary, "state" | "output_directory">): boolean {
  return job.state === "completed" && job.output_directory !== "";
}

export function isTerminalJobState(state: string): boolean {
  return TERMINAL_JOB_STATES.has(state);
}

/**
 * Applies a live JobProgressEvent without allowing stale generations or
 * late "running" events to overwrite an already-terminal state.
 */
export function applyJobProgressEvent(
  prev: JobSummary[],
  event: JobProgressEvent
): JobSummary[] {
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
        untranslated_count: event.untranslated_count ?? 0,
        private_mode: event.private_mode,
        codec: null,
        failure: event.failure,
        stage_order: event.stage_order,
        completed_stages: event.completed_stages,
        resumable: event.resumable,
        run_generation: event.run_generation,
      },
      ...prev,
    ];
  }

  return prev.map((job) => {
    if (job.id !== event.job_id) return job;
    if (event.run_generation < job.run_generation) {
      return job;
    }
    if (
      event.run_generation === job.run_generation &&
      isTerminalJobState(job.state) &&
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
      untranslated_count:
        event.state === "running"
          ? job.untranslated_count
          : (event.untranslated_count ?? job.untranslated_count),
      failure:
        event.state === "running" ? null : (event.failure ?? job.failure),
      stage_order:
        event.stage_order.length > 0 ? event.stage_order : job.stage_order,
      completed_stages: event.completed_stages,
      resumable: event.resumable,
      run_generation: event.run_generation,
    };
  });
}

/**
 * Merges a JobSummary returned by submit_job / resume_job invoke() calls.
 * Protects against IPC race conditions where a terminal or advanced progress
 * event arrives before the invoke() Promise resolves with the initial "running"
 * summary for the same run_generation.
 */
export function mergeJobSummary(
  prev: JobSummary[],
  incoming: JobSummary
): JobSummary[] {
  const existing = prev.find((job) => job.id === incoming.id);
  if (!existing) {
    return [incoming, ...prev];
  }

  if (incoming.run_generation < existing.run_generation) {
    return prev;
  }

  if (incoming.run_generation > existing.run_generation) {
    return [incoming, ...prev.filter((job) => job.id !== incoming.id)];
  }

  // Same run_generation: never regress terminal or already-advanced running state.
  const existingAlreadyAdvanced =
    isTerminalJobState(existing.state) ||
    (existing.state === "running" &&
      incoming.state === "running" &&
      ((!INITIAL_RUNNING_PHASES.has(existing.phase) &&
        INITIAL_RUNNING_PHASES.has(incoming.phase)) ||
        existing.completed > incoming.completed));

  if (existingAlreadyAdvanced) {
    const merged: JobSummary = {
      ...existing,
      source_media: existing.source_media || incoming.source_media,
      output_directory: existing.output_directory || incoming.output_directory,
      codec: existing.codec ?? incoming.codec,
      stage_order:
        existing.stage_order.length > 0
          ? existing.stage_order
          : incoming.stage_order,
    };
    return prev.map((job) => (job.id === incoming.id ? merged : job));
  }

  const merged: JobSummary = {
    ...incoming,
    outputs: incoming.outputs.length > 0 ? incoming.outputs : existing.outputs,
    untranslated_count:
      incoming.untranslated_count > 0
        ? incoming.untranslated_count
        : existing.untranslated_count,
    stage_order:
      incoming.stage_order.length > 0
        ? incoming.stage_order
        : existing.stage_order,
  };
  return [merged, ...prev.filter((job) => job.id !== incoming.id)];
}
