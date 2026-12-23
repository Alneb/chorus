import assert from "node:assert/strict";
import { test } from "node:test";
import { arrangedFor, namedLists, plain, says } from "./search.ts";

const artist = (name: string) => ({ name });
const album = (name: string, by: string) => ({ name, artist: by });
const song = (title: string, by: string) => ({ title, artist: by });

void test("playlists are found by the start of their words", () => {
  const lists = [{ name: "Canción del Verano" }, { name: "Weekly Jams" }];
  assert.deepEqual(namedLists("cancion ver", lists), [lists[0]]);
  assert.deepEqual(namedLists("jam week", lists), [lists[1]]);
  assert.deepEqual(namedLists("ams", lists), []);
  assert.deepEqual(namedLists(" ", lists), []);
});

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

void test("a genre or a name is found by any of its words, however they are written", () => {
  assert.ok(says("dvorak", "Antonín Dvořák"));
  assert.ok(says("bach johann", "Johann Sebastian Bach"));
  assert.ok(says("hip hop", "Hip-Hop") && says("hip-hop", "hip hop"));
  assert.ok(says("core", "Metalcore") && says("  ", "Anything"));
  assert.ok(says("r&b", "Contemporary R&B") && !says("r&b", "Rock ballad"));
});
