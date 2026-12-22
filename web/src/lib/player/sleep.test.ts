// The sleep timer. `npm test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { due, left, timer } from "./sleep.ts";

const song = { song: "a", left: 90_000 };

void test("minutes count from when it was set", () => {
  const t = timer(15, 1000, song);
  assert.ok(t);
  assert.equal(left(t, 62_000), "14 min");
  assert.equal(due(t, 900_999, song), false);
  assert.equal(due(t, 901_000, song), true);
});

void test("the song's end is just before it, or a skip; without a song there is none", () => {
  const t = timer("song", 0, song);
  assert.ok(t);
  assert.equal(left(t, 0), "after this song");
  assert.equal(due(t, 9_000_000, song), false);
  assert.equal(due(t, 1, { song: "a", left: 400 }), true);
  assert.equal(due(t, 1, { song: "b", left: 90_000 }), true);
  assert.equal(due(t, 1, { song: "a", left: undefined }), false);
  assert.equal(timer("song", 0, { song: undefined, left: undefined }), undefined);
});
