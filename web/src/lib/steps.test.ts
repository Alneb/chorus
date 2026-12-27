import assert from "node:assert/strict";
import test from "node:test";
import { isMistake, lastSteps, step, Telling } from "./steps.ts";

void test("the last steps are kept, the oldest first", () => {
  for (let i = 0; i < 70; i++) step(`step ${String(i)}`, new Date(0));
  const lines = lastSteps().split("\n");
  assert.equal(lines.length, 60);
  assert.deepEqual([lines[0], lines[59]], ["00:00:00 step 10", "00:00:00 step 69"]);
});

void test("the same trouble is told once in a while, and never without end", () => {
  const telling = new Telling();
  assert.equal(telling.may("a", 0), true);
  assert.equal(telling.may("a", 60_000), false);
  assert.equal(telling.may("a", 11 * 60_000), true);
  const more = Array.from({ length: 30 }, (_, i) => telling.may(`b${String(i)}`, 0));
  assert.equal(more.filter(Boolean).length, 18);
});

void test("no network is no mistake of the program", () => {
  assert.equal(isMistake(new TypeError("Failed to fetch")), false);
  assert.equal(isMistake(new TypeError("NetworkError when attempting to fetch resource.")), false);
  assert.equal(isMistake(new Error("The list is empty.")), false);
  assert.equal(isMistake(new TypeError("x is undefined")), true);
  assert.equal(isMistake("gone"), false);
});
