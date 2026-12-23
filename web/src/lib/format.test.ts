import assert from "node:assert/strict";
import { test } from "node:test";
import { spelt } from "./format.ts";

void test("the API's names are spelt as people write them", () => {
  assert.deepEqual(["re_recording", "dj_mix", "a_cappella", "live"].map(spelt), ["re-recording", "DJ mix", "a cappella", "live"]);
});
