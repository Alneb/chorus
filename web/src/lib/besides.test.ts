// How a listen's words and its song are compared. `npm test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { clear, together, told } from "./besides.ts";

const song = { title: "Señor Pañuelo", artist: "Björk", album: "Live", duration_ms: 200_000 };

void test("only what tells two songs apart is said to differ", () => {
  assert.deepEqual(told({ title: "Senor panuelo!", artist: "bjork", release: "live", duration_ms: 201_000 }, song), { differs: [], agrees: ["name", "artist", "album", "length"] });
  assert.deepEqual(told({ title: "Señor", artist: "Björk", release: "Debut", duration_ms: 188_000 }, song), { differs: ["another name", "12 s longer"], agrees: ["artist"] });
  const same = (text: [string, string], at: [string, string]): string[] => told({ artist: text[0], title: text[1], release: "Harbour" }, { artist: at[0], title: at[1], album: "Best Of", duration_ms: 0 }).differs;
  assert.deepEqual(same(["Ana Ruiz", "Tide - 2011 Remaster"], ["Ana Ruiz feat. Leo Paz", "Tide (feat. Leo Paz)"]), []);
  assert.deepEqual(same(["Ivan Brahmsky", "Brahmsky: Suite No. 2"], ["Ivan Brahmsky", "Suite No. 2"]), []);
  assert.deepEqual(same(["Ana Ruiz", "Tide"], ["Ana Ruiz", "Tide (KITE flip)"]), ["another version"]);
  assert.deepEqual(same(["Ana Ruiz", "Tide (Live)"], ["Ana Ruiz", "Tide - Live"]), []);
  assert.deepEqual(same(["Ana Ruiz", "Tide"], ["Harbour Tapes", "Tide"]), ["another artist"]);
  assert.deepEqual(same(["加藤花", "Tide"], ["Hana Kato", "Tide"]), ["an artist in another script"]);
  assert.deepEqual(same(["Ana Ruiz", "Tide"], ["Tide", "Ana Ruiz"]), ["title and artist the other way round"]);
});

void test("many are confirmed at once only where every name is equal", () => {
  assert.equal(clear({ title: "Señor Pañuelo", artist: "Björk", release: "Debut" }, song), false);
  assert.equal(clear({ title: "Señor Pañuelo - Remaster", artist: "Björk" }, song), false);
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
