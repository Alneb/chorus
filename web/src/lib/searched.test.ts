import assert from "node:assert/strict";
import test from "node:test";
import { isLink, remembered, wanted } from "./searched.ts";

void test("the last search is first, once however it is written, and only a few are kept", () => {
  assert.deepEqual(remembered(["muse", "dover"], " Dover "), ["Dover", "muse"]);
  assert.deepEqual(remembered(["muse"], "  "), ["muse"]);
  assert.deepEqual(remembered(["muse"], "https://youtu.be/tIOBLlehkpA"), ["muse"]);
  assert.ok(isLink(" https://a.bandcamp.com/track/b") && !isLink("http") && !isLink("say https://"));
  assert.ok(isLink("spotify:track:4uLU6hMCjMI75M1A2tKUQC") && !isLink("spotify: a session: live"));
  const many = "abcdefghij".split("").reduce<string[]>((all, w) => remembered(all, w), []);
  assert.deepEqual(many, ["j", "i", "h", "g", "f", "e", "d", "c"]);
});

void test("an address asks for its words, or for the link another app shared", () => {
  assert.equal(wanted("?q=los+piratas"), "los piratas");
  assert.equal(wanted("?title=A+song&text=Listen%3A+https%3A%2F%2Fexample.org%2Fsong+now"), "https://example.org/song");
  assert.equal(wanted("?text=los%0Apiratas&url="), "los piratas");
  assert.equal(wanted(""), "");
});
