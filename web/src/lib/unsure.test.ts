import assert from "node:assert/strict";
import { test } from "node:test";
import type { Schemas } from "./api/client";
import { causeOf, causes } from "./unsure.ts";

type SongIs = Schemas["SongIs"];
// eslint-disable-next-line @typescript-eslint/consistent-type-assertions -- a test's own song
const track = {} as Schemas["TrackDto"];
const sure: SongIs = { kind: "sure", track };
const guess: SongIs = { kind: "guess", track, others: [] };
// eslint-disable-next-line @typescript-eslint/consistent-type-assertions -- a test's own id
const gone: SongIs = { kind: "silent", recording: "r" as Schemas["RecordingUid"] };
const looked = (lookup: Schemas["StreamLookup"]): SongIs => ({ kind: "unknown", lookup });

void test("each song says why nobody is sure of it", () => {
  assert.equal(causeOf(sure), undefined);
  assert.equal(causeOf(gone), "gone");
  assert.equal(causeOf(looked("no_result")), "nowhere");
  assert.equal(causeOf(looked("no_name")), "nameless");
  assert.equal(causeOf(looked("failed")), "failed");
  assert.equal(causeOf({ kind: "unknown" }), "waiting");
  assert.equal(causeOf(looked("found")), "waiting", "it was found, and the song is gone since: looked for again");
  assert.equal(causeOf(undefined), "waiting");
});

void test("they are counted by cause, what a person can settle first", () => {
  const of = causes([looked("no_result"), sure, { kind: "unknown" }, guess, looked("no_result")]);
  assert.deepEqual(of, [{ cause: "guess", songs: 1 }, { cause: "nowhere", songs: 2 }, { cause: "waiting", songs: 1 }]);
  assert.deepEqual(causes([sure, sure]), []);
});
