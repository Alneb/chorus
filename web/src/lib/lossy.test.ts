import assert from "node:assert/strict";
import { test } from "node:test";
import { lossy } from "./format.ts";

void test("only a compressed file here is worth fetching again", () => {
  assert.equal(lossy({ codec: "vorbis", streamed: null }), true);
  assert.equal(lossy({ codec: "flac" }), false);
  assert.equal(lossy({ codec: "mp3", streamed: "bandcamp" }), false, "it only streams");
});
