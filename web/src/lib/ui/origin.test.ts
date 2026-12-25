import assert from "node:assert/strict";
import { test } from "node:test";
import type { Schemas } from "../api/client";
import { originOf } from "./origin.ts";

const isAlbum = (s: string): s is Schemas["ReleaseUid"] => s !== "";
const id = "a1";
assert.ok(isAlbum(id));
const song = { album: "Lo fi", album_id: id };

void test("the player says what the list was started from", () => {
  assert.deepEqual(originOf({ kind: "liked" }, song, undefined), { line: "Playing from", name: "Loved songs", to: { page: "loved" } });
  assert.equal(originOf({ kind: "search", query: "rain" }, song, undefined).name, "rain");
  assert.deepEqual(originOf({ kind: "mix" }, song, undefined), { line: "On the album", name: "Lo fi", to: { page: "album", id: "a1" }, loose: true });
});

void test("a radio goes before what its queue began as", () => {
  assert.deepEqual(originOf({ kind: "liked" }, song, "Drift"), { line: "Radio", name: "Drift", to: undefined });
});
