import assert from "node:assert/strict";
import { test } from "node:test";
import { moved, versionName, writable } from "./words.ts";

void test("how far the lines were moved is said in words", () => {
  assert.deepEqual([0, 500, -1250].map(moved), ["As written", "0.5 s sooner", "1.25 s later"]);
});

void test("a version is named by what it is and where it comes from", () => {
  assert.equal(versionName({ kind: "original", source: "lrclib", language: null }), "Original, from LRCLIB");
  assert.equal(versionName({ kind: "translation", source: "file", language: "es" }), "Translation (es), from the file beside the song");
});

void test("words are written on from what is shown, timed as it is heard", () => {
  const line = { at_ms: 61_250, text: "One two" };
  const synced = (lines: { at_ms: number; text: string; words?: { at_ms: number; text: string }[] }[]) => ({ type: "synced" as const, lines });
  assert.equal(writable({ content: synced([line, { at_ms: 100, text: "" }]), offset_ms: 250 }), "[01:01.000]One two\n[00:00.000]");
  const words = [{ at_ms: 1000, text: "One " }, { at_ms: 1500, text: "two" }];
  assert.equal(writable({ content: synced([{ at_ms: 1000, text: "One two", words }]), offset_ms: 0 }), "[00:01.000]<00:01.000>One <00:01.500>two");
  assert.equal(writable({ content: { type: "plain", lines: ["a", "", "b"] }, offset_ms: 0 }), "a\n\nb");
  assert.equal(writable({ content: synced([line]), offset_ms: 0, text: "as I wrote it" }), "as I wrote it");
  assert.equal(writable(undefined), "");
});
