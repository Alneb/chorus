// Songs that run into each other, and the equaliser's level. `npm test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { leadsInto, mixed, preamp, startsNow } from "./effects.ts";

void test("songs in a row on an album are never mixed", () => {
  const at = (album_id: string, number: number | null, disc: number | null = 1) => ({ album_id, number, disc });
  assert.equal(leadsInto(at("a", 3), at("a", 4)), true);
  assert.equal(leadsInto(at("a", 3), at("a", 5)), false);
  assert.equal(leadsInto(at("a", 3), at("b", 4)), false);
  assert.equal(leadsInto(at("a", 3), at("a", 4, 2)), false);
  assert.equal(leadsInto(at("a", null), at("a", null)), false);
});

void test("the next song starts a crossfade before the end, not in a short song and not when it is off", () => {
  assert.equal(startsNow(6100, 200_000, 6), false);
  assert.equal(startsNow(6000, 200_000, 6), true);
  assert.equal(startsNow(1000, 200_000, 0), false);
  assert.equal(startsNow(5000, 15_000, 6), false);
});

void test("both songs together stay as strong all the way", () => {
  assert.deepEqual(mixed(0), { old: 1, now: 0 });
  for (const done of [0, 0.2, 0.5, 0.9, 1]) {
    const { old, now } = mixed(done);
    assert.ok(Math.abs(old ** 2 + now ** 2 - 1) < 1e-9);
  }
  assert.equal(mixed(7).now, 1);
});

void test("the largest boost is taken back first", () => {
  assert.equal(preamp([0, -3]), 1);
  assert.ok(Math.abs(preamp([6, 2]) - 0.501) < 0.001);
});
