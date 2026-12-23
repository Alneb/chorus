import assert from "node:assert/strict";
import { test } from "node:test";
import { isTap } from "./tap.ts";

const from = { x: 100, y: 200, ms: 1000, top: 40 };

void test("a short press in one place is a tap", () => {
  assert.equal(isTap(from, { ...from, x: 104, y: 203, ms: 1120 }), true);
});

void test("a drag, a swipe aside, a long press and a list that moved are none", () => {
  assert.equal(isTap(from, { ...from, y: 240, ms: 1120 }), false);
  assert.equal(isTap(from, { ...from, x: 60, ms: 1080 }), false);
  assert.equal(isTap(from, { ...from, ms: 1900 }), false);
  assert.equal(isTap(from, { ...from, ms: 1100, top: 90 }), false);
});
