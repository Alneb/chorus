// How a listen's words and its song are compared. `npm test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { clear, together, told } from "./besides.ts";

const song = { title: "Señor Pañuelo", artist: "Björk", album: "Live", duration_ms: 200_000 };

void test("case, accents and signs make no difference; the rest is said", () => {
  assert.deepEqual(told({ title: "Senor panuelo!", artist: "bjork", release: "live", duration_ms: 201_000 }, song), { differs: [], agrees: ["name", "artist", "album", "length"] });
  assert.deepEqual(told({ title: "Señor", artist: "Björk", release: "Debut", duration_ms: 188_000 }, song), { differs: ["another name", "another album", "12 s longer"], agrees: ["artist"] });
});

void test("another script is another name, never nothing", () => {
  assert.equal(clear({ title: "少年の朝の歌", artist: "平野義久" }, { ...song, title: "少年の歌", artist: "平野義久" }), false);
});

void test("a length nobody sent speaks neither for nor against", () => {
  assert.equal(clear({ title: "Señor Pañuelo", artist: "Björk", duration_ms: null }, song), true);
});

void test("texts taken for one song are one question", () => {
  const texts = [["a", "1"], ["b", undefined], ["c", "1"], ["d", undefined]] as const;
  assert.deepEqual(together(texts, (t) => t[1]).map((g) => g.map((t) => t[0])), [["a", "c"], ["b"], ["d"]]);
});
