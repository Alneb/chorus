import assert from "node:assert/strict";
import { test } from "node:test";
import { arrangedFor, plain } from "./search.ts";

const artist = (name: string) => ({ name });
const album = (name: string, by: string) => ({ name, artist: by });
const song = (title: string, by: string) => ({ title, artist: by });

void test("the artist of that name leads, with their own albums and songs", () => {
  const r = arrangedFor("queen", {
    artists: [artist("Queen Bee"), artist("Queen")],
    albums: [album("The Queen Is Dead", "The Smiths"), album("Jazz", "Queen")],
    tracks: [song("Dancing Queen", "ABBA"), song("Bicycle Race", "Queen")],
  });
  assert.equal(r.top?.kind === "artist" && r.top.artist.name, "Queen");
  assert.equal(r.albums[0]?.name, "Jazz");
  assert.equal(r.tracks[0]?.title, "Bicycle Race");
});

void test("a whole title beats the start of a name", () => {
  const r = arrangedFor("archangel", { artists: [artist("Archangelsk")], albums: [], tracks: [song("Archangel", "Burial")] });
  assert.equal(r.top?.kind, "song");
});

void test("accents, case and marks don't count; nothing found is no top", () => {
  assert.equal(plain("  Beyoncé! "), "beyonce");
  assert.equal(arrangedFor("x", { artists: [], albums: [], tracks: [] }).top, undefined);
});
