import assert from "node:assert/strict";
import { test } from "node:test";
import { begunWith, matching, placesFor } from "./matching.ts";

const labels = (all: readonly { label: string }[]): string[] => all.map((c) => c.label);
const places = [
  { label: "Albums", to: { page: "albums" } },
  { label: "Playlists", to: { page: "playlists" } },
  { label: "Downloads", to: { page: "downloads" } },
  { label: "Tidy up", to: { page: "tidy" } },
] as const;

void test("a command is found by the start of any of its words, in any order", () => {
  const all = [{ label: "Colours: Night" }, { label: "Next song" }, { label: "Next songs" }];
  assert.deepEqual(labels(matching(all, "nig col")), ["Colours: Night"]);
  assert.deepEqual(labels(matching(all, "song nex")), ["Next song", "Next songs"]);
  assert.deepEqual(matching(all, "ext"), []);
  assert.equal(matching(all, " ").length, 3);
});

void test("words that begin a command's name mean the command; a word inside it doesn't", () => {
  const all = [{ label: "Colours: Harbour" }, { label: "Mute" }];
  assert.equal(begunWith(all, "har"), undefined);
  assert.equal(begunWith(all, " MU")?.label, "Mute");
  assert.equal(begunWith(all, " "), undefined);
});

void test("downloads and tidying are offered to who may open them", () => {
  assert.deepEqual(labels(placesFor(places, { guest: false, curate: true, adds: true })), ["Albums", "Playlists", "Downloads", "Tidy up"]);
  assert.deepEqual(labels(placesFor(places, { guest: false, curate: false, adds: false })), ["Albums", "Playlists"]);
  assert.deepEqual(labels(placesFor(places, { guest: false, curate: false, adds: true })), ["Albums", "Playlists", "Downloads"]);
  assert.deepEqual(labels(placesFor(places, { guest: true, curate: false, adds: false })), ["Albums", "Playlists"]);
});
