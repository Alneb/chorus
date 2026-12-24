import assert from "node:assert/strict";
import { test } from "node:test";
import { saidOf } from "./wantedSaid.ts";

void test("a wanted album says what is left to get", () => {
  const today = "2026-12-24";
  const a = { got: false, better: false, have: 0, songs: null, date: "2007" };
  assert.equal(saidOf(a, today), "");
  assert.equal(saidOf({ ...a, date: "2027-01-08" }, today), "Out on 2027-01-08");
  assert.equal(saidOf({ ...a, date: "2028" }, today), "");
  assert.equal(saidOf({ ...a, have: 9, songs: 12 }, today), "9 of 12 songs here");
  assert.equal(saidOf({ ...a, have: 12, songs: 12, better: true }, today), "In better quality");
  assert.equal(saidOf({ ...a, have: 12, songs: 12, got: true }, today), "", "it stands under Here now");
});
