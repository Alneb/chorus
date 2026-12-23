import assert from "node:assert/strict";
import { test } from "node:test";
import { playedLine, spelt } from "./format.ts";

void test("the API's names are spelt as people write them", () => {
  assert.deepEqual(["re_recording", "dj_mix", "a_cappella", "live"].map(spelt), ["re-recording", "DJ mix", "a cappella", "live"]);
});

void test("how often something was played is said as one says it", () => {
  const at = (y: number, m: number, d: number): number => new Date(y, m - 1, d, 13).getTime();
  const now = at(2026, 12, 23);
  assert.equal(playedLine(0, 0, 0, now), "Not played yet");
  assert.equal(playedLine(1, at(2026, 12, 22), at(2026, 12, 22), now), "Played once, yesterday");
  assert.equal(playedLine(3, now, now, now), "Played 3 times, all today");
  assert.equal(playedLine(1234, at(2019, 5, 4), at(2026, 12, 3), now), "Played 1,234 times, first on 4 May 2019, last on 3 December");
});
