import assert from "node:assert/strict";
import { test } from "node:test";
import { waitsAfter } from "./loading.ts";

// Review 2026-12-15 (downloads B2): a pause or a refused autoplay while a song loaded left the
// player "waiting" until another song came.
void test("a pause or a refusal ends the wait for sound", () => {
  assert.equal(waitsAfter("put"), true);
  assert.equal(waitsAfter("stalled"), true);
  for (const event of ["sounds", "paused", "refused", "silent"] as const) assert.equal(waitsAfter(event), false, event);
});
