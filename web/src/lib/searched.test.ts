import assert from "node:assert/strict";
import test from "node:test";
import { isLink, remembered } from "./searched.ts";

void test("the last search is first, once however it is written, and only a few are kept", () => {
  assert.deepEqual(remembered(["muse", "dover"], " Dover "), ["Dover", "muse"]);
  assert.deepEqual(remembered(["muse"], "  "), ["muse"]);
  assert.deepEqual(remembered(["muse"], "https://youtu.be/tIOBLlehkpA"), ["muse"]);
  assert.ok(isLink(" https://a.bandcamp.com/track/b") && !isLink("http") && !isLink("say https://"));
  const many = "abcdefghij".split("").reduce<string[]>((all, w) => remembered(all, w), []);
  assert.deepEqual(many, ["j", "i", "h", "g", "f", "e", "d", "c"]);
});
