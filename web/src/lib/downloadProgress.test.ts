import assert from "node:assert/strict";
import { test } from "node:test";
import { amount, elapsed, progress } from "./downloadProgress.ts";

void test("progress is a whole percentage, or nothing without a known whole", () => {
  assert.equal(progress(0, 100), 0);
  assert.equal(progress(25, 100), 25);
  assert.equal(progress(999, 100), 100);
  assert.equal(progress(5, 0), undefined);
  assert.equal(progress(5, null), undefined);
});

void test("bytes read as part of a whole when there is one", () => {
  assert.equal(amount(500, undefined), "500 bytes");
  assert.equal(amount(500, 0), "500 bytes");
  assert.equal(amount(500, 2000), "500 bytes of 2 KB");
});

void test("elapsed reads in seconds, minutes and hours", () => {
  assert.equal(elapsed(0), "0 s");
  assert.equal(elapsed(12_900), "12 s");
  assert.equal(elapsed(125_000), "2 min 5 s");
  assert.equal(elapsed(3_780_000), "1 h 3 min");
});
