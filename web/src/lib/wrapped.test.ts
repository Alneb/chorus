// A year's story in words. `npm test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { besideReal, bornIn, changed, clocks, dayOf, isOut, latestOut, screens } from "./wrapped.ts";

type Year = Parameters<typeof screens>[0];
const artist = (name: string) => ({ id: name, name, album_count: 1, picture_url: null });
const song = (title: string, by: string, plays: number) => ({ track: { id: title, recording: title, title, artist: by, album: "", cover_url: null }, plays });
// eslint-disable-next-line @typescript-eslint/consistent-type-assertions -- only what a story looks at
const year = {
  year: 2026, until: "2026-11-15", plays: 100, minutes: 20_425, days: [1, 0, 3],
  longest: { date: "2026-07-01", minutes: 458 }, first: { track: song("Tap", "Gizz", 1).track, date: "2026-01-01", time: "01:00" },
  songs: [song("W", "Alcalá", 44), song("S", "Alcalá", 39), song("C", "Alcalá", 37), song("N", "Mala", 35), song("Q", "Rebrote", 33)],
  artists: [{ artist: artist("Alcalá"), plays: 369, months: [1] }, { artist: artist("Extremo"), plays: 250, months: [2] }],
  remarkable: [{ date: "2026-01-12", why: { kind: "one_artist", artist: artist("Rosalia"), plays: 41, of: 60 } }, { date: "2026-03-27", why: { kind: "old", year: 1978 } }],
  age: { age: 26, middle_year: 2018, was: 35 }, came_back: [], years: [], most_played: [],
} as unknown as Year;

void test("a story has a screen for each thing there is to tell, and none for the rest", () => {
  const all = screens(year);
  assert.deepEqual(all.map((s) => s.id), ["first", "minutes", "guess", "song", "race", "one_artist", "old", "age", "end"]);
  const says = (id: string) => all.find((s) => s.id === id)?.text;
  assert.equal(says("minutes"), "That is 14 days without a break. Each line is one day of the year. The longest listening was on 1 July: 7 hours.");
  assert.equal(says("song"), "Alcalá, 44 times. Three of your five most played songs are theirs.");
  assert.equal(says("one_artist"), "41 of the 60 songs you played that day were theirs.");
  assert.equal(says("age"), "Half of what you played came out in 2018 or later. Whoever was 18 then is 26 now. In 2025 it was 35.");
});

void test("a personality is told against the year before", () => {
  const is = { new_artists: 0.27, variety: 0.64, new_releases: 0.39, albums: 0.2 };
  const was = { new_artists: 0.21, variety: 0.34, new_releases: 0.13, albums: 0.19 };
  assert.equal(changed({ name: "", is, was }, 2026), "Compared with 2025: fewer repeats, more new releases and more new artists.");
  assert.equal(changed({ name: "", is, was: is }, 2026), "You listen as you did in 2025.");
  assert.equal(changed({ name: "", is, was: null }, 2026), "This is how you listen.");
});

void test("the listening age beside the real one", () => {
  assert.equal(besideReal(26, 1996, 2026), "You turned 30: your ears are 4 years younger.");
  assert.equal(besideReal(31, 1996, 2026), "You turned 30: your ears are a year older.");
  assert.equal(besideReal(30, 1996, 2026), "Just as old as you turned in 2026.");
  assert.deepEqual([bornIn(" 1996 ", 2026), bornIn("96", 2026), bornIn("2030", 2026), bornIn("", 2026)], [1996, undefined, undefined, undefined]);
});

void test("a story comes out in December", () => {
  assert.equal(isOut(2026, new Date(2026, 10, 30)), false);
  assert.equal(latestOut(new Date(2026, 11, 1)), 2026);
  assert.equal(latestOut(new Date(2026, 5, 1)), 2025);
  assert.equal(dayOf("2024-06-12", 2026), "12 June 2024");
  assert.equal(typeof clocks(2026).january_offset_minutes, "number");
});
