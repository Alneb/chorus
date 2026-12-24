import assert from "node:assert/strict";
import { test } from "node:test";
import { sensible, tidying } from "./playlistFolders.ts";

const folder = (id: string, name: string, parent: string | null = null) => ({ id, name, parent });
const list = (id: string, at: string | null) => ({ id, folder: at });

void test("ListenBrainz's years and weeks are one folder; one's own years stay", () => {
  assert.deepEqual(sensible(["ListenBrainz_recommendations", "2026", "W26"]), ["ListenBrainz"]);
  assert.deepEqual(sensible(["Imports", "Spotify"]), ["Spotify"]);
  assert.deepEqual(sensible(["Imports"]), []);
  assert.deepEqual(sensible(["Trips", "2024"]), ["Trips", "2024"]);
});

void test("tidying moves the playlists of odd folders, and takes the innermost folders first", () => {
  const folders = [folder("lb", "ListenBrainz_recommendations"), folder("y", "2026", "lb"), folder("w", "W26", "y"), folder("own", "Trips")];
  const plan = tidying(folders, [list("a", "w"), list("b", "own"), list("c", null)]);
  assert.deepEqual(plan.moves, [{ list: "a", to: ["ListenBrainz"] }]);
  assert.deepEqual(plan.gone, ["w", "y", "lb"]);
});

void test("a sensible set of folders is left alone", () => {
  assert.deepEqual(tidying([folder("lb", "ListenBrainz"), folder("s", "Spotify")], [list("a", "lb"), list("b", "s")]), { moves: [], gone: [] });
});
