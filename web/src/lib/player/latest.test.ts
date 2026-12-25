import assert from "node:assert/strict";
import { test } from "node:test";
import { begun } from "./latest.ts";

void test("what was started last plays; a slower start before it gives way", () => {
  const radio = begun();
  assert.equal(radio(), true);
  const album = begun();
  assert.equal(radio(), false);
  assert.equal(album(), true);
});
