import assert from "node:assert/strict";
import { test } from "node:test";
import { meant, wayOf } from "./swipe.ts";

void test("a swipe has one clear way", () => {
  assert.equal(wayOf(3, 4), undefined, "a tap");
  assert.equal(wayOf(40, 5), "right");
  assert.equal(wayOf(-40, 5), "left");
  assert.equal(wayOf(5, 60), "down");
  assert.equal(wayOf(5, -60), "up");
  assert.equal(wayOf(30, 30), undefined, "neither");
});

void test("far or fast is meant, a little nudge isn't", () => {
  assert.ok(meant(120, 0));
  assert.ok(meant(40, 0.9));
  assert.ok(!meant(40, 0.1));
  assert.ok(!meant(12, 2));
});
