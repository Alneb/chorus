import assert from "node:assert/strict";
import { test } from "node:test";
import { apart, lines, there } from "./sideBySide.ts";

const fact = (title: string, track_position: number, disc?: number): Parameters<typeof there>[0][number] => ({ title, track_position, disc: disc ?? null, artists: [], isrcs: [], length_ms: 1000 });
const song = (title: string, disc: number, position: number): Parameters<typeof lines>[0][number][number] => ({ title, disc, position, length: 1000 });

void test("a song missing here leaves its place empty, the rest stay beside each other", () => {
  const got = lines([[song("One", 1, 1), song("Three", 1, 3)], there([fact("One", 1), fact("Two", 2), fact("Three", 3)])]);
  assert.deepEqual(got.map((l) => l.songs.map((s) => s?.title)), [["One", "One"], [undefined, "Two"], ["Three", "Three"]]);
});

void test("discs a source doesn't name are told by the numbers beginning again", () => {
  assert.deepEqual(there([fact("A", 1), fact("B", 2), fact("C", 1)]).map((t) => t.disc), [1, 1, 2]);
  assert.deepEqual(there([fact("A", 1, 1), fact("C", 1, 2)]).map((t) => t.disc), [1, 2]);
});

void test("signs, accents and two seconds don't set two songs apart", () => {
  assert.deepEqual(apart({ title: "Café!", length: 60_000 }, { title: "cafe", length: 61_500 }), { title: false, length: false });
  assert.deepEqual(apart({ title: "Song", length: 60_000 }, { title: "Song (live)", length: 90_000 }), { title: true, length: true });
  assert.deepEqual(apart(undefined, { title: "Two", length: null }), { title: true, length: false });
  assert.deepEqual(apart({ title: "Song", length: null }, { title: "Song", length: 5 }), { title: false, length: false });
});
