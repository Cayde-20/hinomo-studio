import { test } from "node:test";
import assert from "node:assert/strict";
import { recoveryDetails } from "../privateRecovery.ts";
import {
  discardPrivateRecoverySession,
  listRecoverablePrivateSessions,
  resumePrivateRecoverySession,
} from "../tauriBridge.ts";

const session = {
  session_id: "internal-id", kind: "kukkiri_parts", completed_parts: 3, total_parts: 8,
  total_bytes: 12_500_000, updated_epoch_s: 1, can_resume: true, model_label: "kiyo-v4",
};

test("Recovery details expose only progress, size and model", () => {
  assert.equal(recoveryDetails(session), "3 / 8 · 12.5 MB · kiyo-v4");
  assert.equal(recoveryDetails({ ...session, model_label: null }), "3 / 8 · 12.5 MB");
  assert.equal(recoveryDetails({ ...session, model_label: "/source/movie.mp4" }), "3 / 8 · 12.5 MB");
  assert.equal(recoveryDetails({ ...session, model_label: "movie.mp4" }), "3 / 8 · 12.5 MB");
});

test("Browser recovery has no sessions and does not echo the output folder", async () => {
  assert.deepEqual(await listRecoverablePrivateSessions(), []);
  assert.equal(await discardPrivateRecoverySession("id"), false);
  const job = await resumePrivateRecoverySession("id", "private-output");
  assert.equal(job.private_mode, true);
  assert.equal(job.output_directory, "");
});

test("Recovery IPC never sends a hidden destination when sameAsSource is enabled", async () => {
  const calls: unknown[] = [];
  const mock = {
    __TAURI_INTERNALS__: {
      invoke: async (command: string, args: unknown) => {
        calls.push([command, args]);
        return command === "list_recoverable_private_sessions" ? [session] : true;
      },
    },
  };
  Object.defineProperty(globalThis, "window", { value: mock, configurable: true });
  try {
    assert.deepEqual(await listRecoverablePrivateSessions(), [session]);
    await resumePrivateRecoverySession("id");
    await resumePrivateRecoverySession("id", " selected ");
    await resumePrivateRecoverySession("id", "D:\\Synthetic-A", true);
    assert.equal(await discardPrivateRecoverySession("id"), true);
    assert.deepEqual(calls, [
      ["list_recoverable_private_sessions", {}],
      ["resume_private_recovery_session", { sessionId: "id", outputDirectory: null, sameAsSource: false }],
      ["resume_private_recovery_session", { sessionId: "id", outputDirectory: "selected", sameAsSource: false }],
      ["resume_private_recovery_session", { sessionId: "id", outputDirectory: null, sameAsSource: true }],
      ["discard_private_recovery_session", { sessionId: "id" }],
    ]);
  } finally {
    Reflect.deleteProperty(globalThis, "window");
  }
});
