import assert from "node:assert/strict";
import { test } from "node:test";
import { byTie } from "./songTies.ts";

void test("songs made from one another stand under what they are to it", () => {
  const kinds = byTie([
    { tie: "samples", outgoing: true, song: "A" },
    { tie: "remix_of", outgoing: false, song: "B" },
    { tie: "remix_of", outgoing: false, song: "C" },
  ]);
  assert.deepEqual(kinds.map((k) => [k.title, k.songs]), [["Samples", ["A"]], ["Remixes", ["B", "C"]]]);
});
