import assert from "node:assert/strict";
import { test } from "node:test";
import { appUpdateResult, appVersionLabel, currentAppVersionLabel, sessionDismissal, shouldShowAppUpdateBanner } from "../appUpdate.ts";
import { checkAppUpdate, dismissAppUpdate, openAppRelease } from "../tauriBridge.ts";
import type { AppUpdate } from "../types.ts";

test("Only an available app release shows the banner", () => {
  const update: AppUpdate = {
    status: "update_available", current_version: "1.2.2", latest_version: "1.2.3",
    latest_tag: "v1.2.3", summary: "", release_url: "", auto_check_updates: true,
  };
  assert.equal(shouldShowAppUpdateBanner(update), true);
  assert.equal(shouldShowAppUpdateBanner(null), false);
  assert.equal(shouldShowAppUpdateBanner(undefined), false);
  for (const status of ["up_to_date", "unavailable", "dismissed"] as const) {
    assert.equal(shouldShowAppUpdateBanner({ ...update, status }), false);
  }
});

test("App version labels preserve a single prefix and empty versions", () => {
  assert.equal(appVersionLabel("1.10.0"), "v1.10.0");
  assert.equal(appVersionLabel("v1.2.2"), "v1.2.2");
  assert.equal(appVersionLabel(""), "");
});

test("Browser preview keeps app update actions local", async () => {
  const preview = await checkAppUpdate(false, true);
  assert.equal(preview.status, "unavailable");
  assert.equal(preview.release_url, "");
  assert.deepEqual(await dismissAppUpdate("v1.2.3"), preview);
  await openAppRelease("https://example.org/");
});

test("Private manual results stay session-only after returning to normal mode", () => {
  const release: AppUpdate = {
    status: "update_available", current_version: "1.2.2", latest_version: "1.2.3",
    latest_tag: "v1.2.3", summary: "", release_url: "", auto_check_updates: true,
  };
  const result = appUpdateResult(release, true, "");
  const dismissed = sessionDismissal(result, false);
  assert.equal(dismissed?.status, "dismissed");
  assert.equal(shouldShowAppUpdateBanner(dismissed), false);
  assert.equal(appUpdateResult(release, false, release.latest_tag).status, "dismissed");
  assert.equal(sessionDismissal(appUpdateResult(release, false, ""), false), null);
  assert.equal(sessionDismissal(release, true)?.status, "dismissed");
});

test("Current version survives an interrupted initial update check", async () => {
  assert.equal(currentAppVersionLabel(null), "v1.2.2");
  const preview = await checkAppUpdate(false, false);
  assert.equal(currentAppVersionLabel({ ...preview, current_version: "" }), "v1.2.2");
  assert.equal(currentAppVersionLabel(preview), "v1.2.2");
});
