import assert from "node:assert/strict";
import { test } from "node:test";
import { atEnd, gapSaid, patience, pauseBefore, startAt } from "./onward.ts";

void test("a server that is away is asked again, later each time, at most every ten seconds", () => {
  assert.deepEqual([0, 1, 2, 3, 4, 50].map(pauseBefore), [1000, 2000, 4000, 8000, 10_000, 10_000]);
});

void test("a song handed over past its end begins again", () => {
  assert.equal(startAt(307_919, 259_147), 0);
  assert.equal(startAt(100_000, 259_147), 100_000);
  assert.equal(startAt(100_000, null), 100_000, "a length nobody knows");
});

void test("silence at the very end is the end", () => {
  assert.ok(patience(259_000, 259_147) < patience(10_000, 259_147));
  assert.ok(!atEnd(5000, 0), "a length nobody knows");
});

void test("a gap between two songs is told with what happened in it, a short one isn't", () => {
  assert.equal(gapSaid(1000, 3000, ["advanced"]), undefined);
  assert.equal(gapSaid(1000, 46_700, ["advanced", "stream failed"]), "the next song came 45.7 s after the end; advanced; stream failed");
});
