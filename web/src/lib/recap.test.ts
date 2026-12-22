// What a recap tells and how it is called. `npm test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { against, called, monthsOf, yearsSince } from "./recap.ts";

const now = new Date(2026, 11, 22);

void test("the years and months there are to tell", () => {
  assert.deepEqual(yearsSince(2024, now), [2026, 2025, 2024]);
  assert.deepEqual(yearsSince(null, now), [2026]);
  assert.deepEqual(monthsOf(2026, new Date(2026, 1, 3)), [1, 2]);
  assert.equal(monthsOf(2025, now).length, 12);
  assert.equal(called({ year: 2026, month: null }), "2026");
  assert.equal(called({ year: 2026, month: 3 }), "March 2026");
});

void test("a time beside the one before it", () => {
  const year = { year: 2026, month: null };
  assert.equal(against(150, 100, year), "50 % more than in 2025");
  assert.equal(against(80, 100, { year: 2026, month: 1 }), "20 % fewer than in December");
  assert.equal(against(102, 100, year), "about as many as in 2025");
  assert.equal(against(400, 100, year), "4 times as many as in 2025");
  assert.equal(against(400, 3, year), "", "too little to compare with");
});
