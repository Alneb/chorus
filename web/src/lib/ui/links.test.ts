// Where names lead. `npm test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import type { Schemas } from "../api/client";
import { albumTo, artistTo, songTo } from "./links.ts";

const isId = (s: string): s is Schemas["ArtistUid"] & Schemas["ReleaseUid"] & Schemas["RecordingUid"] => s !== "";
function id(s: string): Schemas["ArtistUid"] & Schemas["ReleaseUid"] & Schemas["RecordingUid"] {
  assert.ok(isId(s));
  return s;
}

void test("each name goes to its own page", () => {
  assert.deepEqual(songTo(id("r1")), { page: "song", id: "r1" });
  assert.deepEqual(artistTo(id("p1")), { page: "artist", id: "p1" });
  assert.deepEqual(albumTo(id("a1")), { page: "album", id: "a1" });
});

void test("a name with nothing behind it stays words", () => {
  assert.equal(songTo(null), undefined);
  assert.equal(artistTo(undefined), undefined);
  assert.equal(albumTo(null), undefined);
});
