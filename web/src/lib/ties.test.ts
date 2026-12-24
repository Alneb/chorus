import assert from "node:assert/strict";
import test from "node:test";
import { TIE_CHOICES, tieName } from "./ties.ts";

void test("each way of belonging together has its own words", () => {
  assert.equal(tieName({ kind: "member_of", outgoing: true }), "Member of");
  assert.equal(tieName({ kind: "member_of", outgoing: false }), "Members");
  assert.equal(new Set(TIE_CHOICES.map((c) => c.label)).size, TIE_CHOICES.length);
  assert.equal(new Set(TIE_CHOICES.map((c) => c.key)).size, TIE_CHOICES.length);
});
