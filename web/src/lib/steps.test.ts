import assert from "node:assert/strict";
import test from "node:test";
import { isMistake, lastSteps, step, Suggesting, Telling } from "./steps.ts";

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

void test("a report is suggested seldom, and never twice about one thing", () => {
  const [suggesting, hour] = [new Suggesting(), 60 * 60_000];
  assert.equal(suggesting.may("a", 0), true);
  assert.equal(suggesting.may("b", 60_000), false, "a minute later");
  assert.equal(suggesting.may("a", hour), false, "they saw it");
  assert.deepEqual([1, 2, 3].map((n) => suggesting.may(`c${String(n)}`, n * hour)), [true, true, false], "three a visit");
});

void test("no network is no mistake of the program", () => {
  assert.equal(isMistake(new TypeError("Failed to fetch")), false);
  assert.equal(isMistake(new TypeError("NetworkError when attempting to fetch resource.")), false);
  assert.equal(isMistake(new Error("The list is empty.")), false);
  assert.equal(isMistake(new TypeError("x is undefined")), true);
  assert.equal(isMistake("gone"), false);
});
