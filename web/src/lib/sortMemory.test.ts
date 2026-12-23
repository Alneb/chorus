// Which list remembers which order. `npm test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { chosen, isUsual, ordersOf, withChoice, type Kept } from "./sortMemory.ts";

const byYear = { by: "year", reversed: false } as const;
const own = { by: "own", reversed: false } as const;

void test("each playlist remembers its own order (owner, 2026-12-15)", () => {
  const kept = withChoice({}, { playlist: "a" }, byYear);
  assert.deepEqual(chosen(kept, { playlist: "a" }), byYear);
  assert.deepEqual(chosen(kept, { playlist: "b" }), own, "another playlist is untouched");
  const both = withChoice(kept, { playlist: "b" }, { by: "title", reversed: true });
  assert.deepEqual(chosen(both, { playlist: "a" }), byYear);
  assert.deepEqual(chosen(both, { playlist: "b" }), { by: "title", reversed: true });
});

void test("other views keep one choice per kind", () => {
  const kept = withChoice({}, "loved", byYear);
  assert.deepEqual(chosen(kept, "loved"), byYear);
  assert.deepEqual(chosen(kept, { playlist: "a" }), own);
});

void test("the order all playlists used to share is not read", () => {
  assert.deepEqual(chosen({ playlist: byYear }, { playlist: "a" }), own);
});

void test("the usual order is no choice, and a kept one that isn't an order any more is ignored", () => {
  const kept = withChoice({ "playlist:a": byYear, loved: byYear }, { playlist: "a" }, own);
  assert.deepEqual(kept, { loved: byYear });
  assert.ok(isUsual(kept, { playlist: "a" }));
  const odd: Kept = { album: { by: "added", reversed: false }, search: "x" };
  assert.deepEqual(chosen(odd, "album"), own, "an album's songs have no date added");
  assert.ok(isUsual(odd, "search"));
});

void test("genres and composers go by name or by how many songs", () => {
  assert.deepEqual(ordersOf("genres"), ["title", "songs"]);
  assert.deepEqual(ordersOf("composers"), ["title", "songs"]);
  assert.ok(ordersOf("playlists").includes("owner"), "the playlists keep theirs");
});
