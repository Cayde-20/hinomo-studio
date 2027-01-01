import assert from "node:assert/strict";
import test from "node:test";
import {
  applyJobProgressEvent,
  canOpenJobOutput,
  mergeJobSummary,
} from "../src/lib/jobState.ts";

function makeSummary(overrides = {}) {
  return {
    id: "job-1",
    source_media: "source.mp4",
    output_directory: "outputs",
    state: "running",
    phase: "queued",
    completed: 0,
    total: 1,
    message: null,
    outputs: [],
    untranslated_count: 0,
    private_mode: false,
    codec: "hevc",
    failure: null,
    stage_order: ["watermark_removal", "mosaic_restoration"],
    completed_stages: [],
    resumable: false,
    run_generation: 1,
    ...overrides,
  };
}

function makeEvent(overrides = {}) {
  return {
    job_id: "job-1",
    stage_id: "completed",
    state: "completed",
    phase: "completed",
    completed: 1,
    total: 1,
    message: null,
    outputs: [{ kind: "video", path: "outputs/video-1.mp4" }],
    untranslated_count: 0,
    failure: null,
    private_mode: false,
    stage_order: ["watermark_removal", "mosaic_restoration"],
    completed_stages: ["watermark_removal", "mosaic_restoration"],
    resumable: false,
    run_generation: 1,
    ...overrides,
  };
}

test("terminal event arriving before submit_job invoke resolve is never reverted to running", () => {
  const afterEvent = applyJobProgressEvent([], makeEvent());
  assert.equal(afterEvent.length, 1);
  assert.equal(afterEvent[0].state, "completed");

  const afterLateInvoke = mergeJobSummary(afterEvent, makeSummary());
  assert.equal(afterLateInvoke.length, 1);
  assert.equal(afterLateInvoke[0].state, "completed");
  assert.equal(afterLateInvoke[0].phase, "completed");
  assert.equal(afterLateInvoke[0].outputs.length, 1);
  // Static metadata missing from event should still be backfilled from summary.
  assert.equal(afterLateInvoke[0].source_media, "source.mp4");
  assert.equal(afterLateInvoke[0].output_directory, "outputs");
  assert.equal(afterLateInvoke[0].codec, "hevc");
});

test("fast failure arriving before resume_job invoke resolve stays failed and resumable", () => {
  const initialFailed = [
    makeSummary({
      state: "failed",
      phase: "failed",
      completed_stages: ["watermark_removal"],
      resumable: true,
      failure: "stage 2 failed",
      run_generation: 1,
    }),
  ];

  // Generation 2 fails fast and emits event before invoke() resolves.
  const afterFastFailure = applyJobProgressEvent(
    initialFailed,
    makeEvent({
      stage_id: "failed",
      state: "failed",
      phase: "failed",
      outputs: [],
      failure: "stage 2 failed again",
      completed_stages: ["watermark_removal"],
      resumable: true,
      run_generation: 2,
    })
  );
  assert.equal(afterFastFailure[0].state, "failed");
  assert.equal(afterFastFailure[0].run_generation, 2);

  // Late resume_job invoke() response with state="running", run_generation=2 must NOT revert.
  const afterLateResumeSummary = mergeJobSummary(
    afterFastFailure,
    makeSummary({
      state: "running",
      phase: "resuming",
      completed_stages: ["watermark_removal"],
      resumable: false,
      run_generation: 2,
    })
  );
  assert.equal(afterLateResumeSummary[0].state, "failed");
  assert.equal(afterLateResumeSummary[0].resumable, true);
  assert.equal(afterLateResumeSummary[0].failure, "stage 2 failed again");
});

test("advanced running progress arriving before invoke resolve is not rewound to queued", () => {
  const afterProgress = applyJobProgressEvent(
    [],
    makeEvent({
      stage_id: "watermark-removal",
      state: "running",
      phase: "stage",
      completed: 18,
      total: 24,
      outputs: [],
      completed_stages: [],
      run_generation: 1,
    })
  );
  const afterLateInvoke = mergeJobSummary(afterProgress, makeSummary());
  assert.equal(afterLateInvoke[0].phase, "stage");
  assert.equal(afterLateInvoke[0].completed, 18);
  assert.equal(afterLateInvoke[0].total, 24);
  assert.equal(afterLateInvoke[0].source_media, "source.mp4");
});

test("higher run_generation from explicit resume cleanly transitions failed -> running", () => {
  const failed = [
    makeSummary({
      state: "failed",
      phase: "failed",
      completed_stages: ["watermark_removal"],
      resumable: true,
      failure: "injected error",
      run_generation: 1,
    }),
  ];

  const resumed = mergeJobSummary(
    failed,
    makeSummary({
      state: "running",
      phase: "resuming",
      completed_stages: ["watermark_removal"],
      resumable: false,
      failure: null,
      run_generation: 2,
    })
  );
  assert.equal(resumed[0].state, "running");
  assert.equal(resumed[0].phase, "resuming");
  assert.equal(resumed[0].run_generation, 2);
  assert.equal(resumed[0].failure, null);

  // Stale generation-1 event arriving late is ignored.
  const afterStale = applyJobProgressEvent(
    resumed,
    makeEvent({
      state: "failed",
      phase: "failed",
      failure: "stale error",
      run_generation: 1,
    })
  );
  assert.equal(afterStale[0].state, "running");
  assert.equal(afterStale[0].run_generation, 2);
});

test("untranslated_count is preserved when terminal event arrives before late invoke summary", () => {
  const afterTerminal = applyJobProgressEvent(
    [],
    makeEvent({
      state: "completed",
      phase: "completed",
      untranslated_count: 3,
      outputs: [
        { kind: "video", path: "outputs/video-1.mp4" },
        { kind: "subtitle_track", path: "outputs/video-1.ko.srt" },
      ],
    })
  );
  assert.equal(afterTerminal[0].untranslated_count, 3);

  const afterLateInvoke = mergeJobSummary(
    afterTerminal,
    makeSummary({ untranslated_count: 0 })
  );
  assert.equal(afterLateInvoke[0].state, "completed");
  assert.equal(afterLateInvoke[0].untranslated_count, 3);

  // Late running event for the same generation must not clear untranslated_count or terminal state.
  const afterLateRunning = applyJobProgressEvent(
    afterLateInvoke,
    makeEvent({
      state: "running",
      phase: "stage",
      completed: 1,
      total: 2,
      untranslated_count: 0,
    })
  );
  assert.equal(afterLateRunning[0].state, "completed");
  assert.equal(afterLateRunning[0].untranslated_count, 3);
});

test("completed output actions never reveal a redacted private folder", () => {
  assert.equal(canOpenJobOutput(makeSummary({state: "completed", private_mode: true, output_directory: ""})), false);
  assert.equal(canOpenJobOutput(makeSummary({state: "completed", private_mode: true})), true);
  assert.equal(canOpenJobOutput(makeSummary({state: "completed"})), true);
  assert.equal(canOpenJobOutput(makeSummary({state: "running"})), false);
});
