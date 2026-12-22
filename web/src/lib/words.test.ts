import assert from "node:assert/strict";
import { test } from "node:test";
import { moved, versionName } from "./words.ts";

void test("how far the lines were moved is said in words", () => {
  assert.deepEqual([0, 500, -1250].map(moved), ["As written", "0.5 s sooner", "1.25 s later"]);
});

void test("a version is named by what it is and where it comes from", () => {
  assert.equal(versionName({ kind: "original", source: "lrclib", language: null }), "Original, from LRCLIB");
  assert.equal(versionName({ kind: "translation", source: "file", language: "es" }), "Translation (es), from the file beside the song");
});
