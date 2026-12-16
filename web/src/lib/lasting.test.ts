import assert from "node:assert/strict";
import test from "node:test";
import { good, outdated } from "./lasting.ts";

const DAY = 86_400_000;

void test("an answer is shown again for six days, by the build that kept it", () => {
  const now = 100 * DAY;
  assert.ok(good({ at: now - 5 * DAY, build: "a" }, "a", now));
  assert.ok(!good({ at: now - 7 * DAY, build: "a" }, "a", now));
  assert.ok(!good({ at: now, build: "b" }, "a", now));
  // A clock set back: nobody knows how old it is.
  assert.ok(!good({ at: now + DAY, build: "a" }, "a", now));
  assert.ok(!good(undefined, "a", now));
});

void test("the old ones go first when there are too many", () => {
  const now = 100 * DAY;
  const rows = [1, 2, 3, 9].map((d) => ({ key: `d${String(d)}`, at: now - d * DAY, build: "a" }));
  assert.deepEqual(outdated([...rows, { key: "other", at: now, build: "b" }], "a", now, 2), ["d3", "d9", "other"]);
});
