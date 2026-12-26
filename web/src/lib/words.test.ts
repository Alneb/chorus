import assert from "node:assert/strict";
import { test } from "node:test";
import { draft, hiddenTimes, moved, ownLatin, shownTimes, timed, versionName } from "./words.ts";

void test("how far the lines were moved is said in words", () => {
  assert.deepEqual([0, 500, -1250].map(moved), ["As written", "0.5 s sooner", "1.25 s later"]);
});

void test("a version is named by what it is and where it comes from", () => {
  assert.equal(versionName({ kind: "original", source: "lrclib", language: null }), "Original, from LRCLIB");
  assert.equal(versionName({ kind: "translation", source: "file", language: "es" }), "Translation (es), from the file beside the song");
});

type Content = Parameters<typeof draft>[0] & object;
const line = (at_ms: number, text: string, words?: { at_ms: number; text: string }[]) => ({ at_ms, text, ...(words === undefined ? {} : { words }) });
const synced = (...lines: ReturnType<typeof line>[]): Content["content"] => ({ type: "synced", lines });

void test("a song's own romanised version stands under its lines", () => {
  const plain = (...lines: string[]): Content["content"] => ({ type: "plain", lines });
  const shown = { kind: "original" as const, content: synced(line(10_000, "夜"), line(20_000, ""), line(30_000, "Oh"), line(40_000, "星")), offset_ms: 0 };
  const own = (content: Content["content"]) => ownLatin([shown, { kind: "romanised", content, offset_ms: 0 }], shown);
  const both = ["Yo", "", "", "Hoshi"];
  assert.deepEqual(own(plain("Yo", "Oh", "Hoshi")), both, "without times, line for line");
  assert.deepEqual(own(synced(line(5000, "Title"), line(10_200, "Yo"), line(30_000, "Oh"), line(40_000, "Hoshi"))), both, "by their times");
  assert.equal(own(plain("One", "Two")), undefined, "other lines: no guess");
  assert.equal(ownLatin([shown], shown), undefined);
});

void test("words are written without their times, which are kept", () => {
  const d = draft({ content: synced(line(1000, "One"), line(4000, "Too"), line(7000, ""), line(9000, "Three")), offset_ms: 0 });
  assert.equal(d.text, "One\nToo\n\nThree");
  assert.equal(timed(d.lines, d.text), "[00:01.000]One\n[00:04.000]Too\n[00:07.000]\n[00:09.000]Three");
  assert.equal(timed(d.lines, "One\nTwo\n\nThree"), "[00:01.000]One\n[00:04.000]Two\n[00:07.000]\n[00:09.000]Three", "a corrected line");
  assert.equal(timed(d.lines, "One\nToo\nand a half\n\nThree\nFour\n"), "[00:01.000]One\n[00:04.000]Too\n[00:05.500]and a half\n[00:07.000]\n[00:09.000]Three\n[00:12.000]Four", "new lines");
  assert.equal(timed(d.lines, "One\nThree"), "[00:01.000]One\n[00:09.000]Three", "lines taken out");
});

void test("the times are those its listener hears, and each word keeps its own", () => {
  const d = draft({ content: synced(line(61_250, "One two", [{ at_ms: 61_250, text: "One " }, { at_ms: 61_750, text: "two" }])), offset_ms: 250 });
  assert.equal(shownTimes(d), "[01:01.000]<01:01.000>One <01:01.500>two");
  assert.equal(draft({ content: synced(line(1000, "Mine")), offset_ms: 250, text: "[00:01.00]Mine" }).lines[0]?.at, 1000, "their own words keep the offset beside them");
});

void test("times can be shown, changed and put away again", () => {
  const d = hiddenTimes("[00:01.00]One\n[00:02.50]Two\nThree");
  assert.equal(d.text, "One\nTwo\nThree");
  assert.equal(shownTimes(d), "[00:01.000]One\n[00:02.500]Two\n[00:05.500]Three");
  assert.deepEqual(hiddenTimes("One\nTwo"), { text: "One\nTwo", lines: [] });
  assert.deepEqual(draft(undefined), { text: "", lines: [] });
  assert.equal(shownTimes(draft({ content: { type: "plain", lines: ["a", "", "b"] }, offset_ms: 0 })), "a\n\nb");
});
