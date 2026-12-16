// What isn't music is jumped over. `npm test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { Skips } from "./skips.ts";

const part = (start_ms: number, end_ms: number) => ({ start_ms, end_ms });

void test("touching parts are one jump, and each is skipped once", () => {
  const s = new Skips([part(200_000, 230_000), part(0, 12_000), part(225_000, 240_000)]);
  assert.equal(s.take(0, 300_000), 12_000);
  assert.equal(s.take(3_000, 300_000), undefined, "going back plays it");
  assert.equal(s.take(100_000, 300_000), undefined);
  assert.equal(s.take(200_100, 300_000), 240_000);
});

void test("a part at the end leaves the song its last moment, and a tiny one is left alone", () => {
  assert.equal(new Skips([part(280_000, 300_000)]).take(281_000, 300_000), 299_500);
  assert.equal(new Skips([part(280_000, 300_000)]).take(299_700, 300_000), undefined);
  assert.equal(new Skips([part(5_000, 5_900)]).take(5_100, 300_000), undefined);
  assert.equal(new Skips().take(0, 0), undefined);
});
