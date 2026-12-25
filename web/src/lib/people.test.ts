import assert from "node:assert/strict";
import { test } from "node:test";
import type { Schemas } from "./api/client";
import { deed, takers } from "./people.ts";

const person = (name: string, role: Schemas["PersonDto"]["role"], what: string | null = null): Schemas["PersonDto"] => ({ artist: null, name, credited_as: null, role, what });
// eslint-disable-next-line @typescript-eslint/consistent-type-assertions -- a made-up id
const id = (n: number): Schemas["RecordingUid"] => String(n) as Schemas["RecordingUid"];
const [one, two] = [id(1), id(2)];
const said: Schemas["AlbumPeopleDto"] = {
  discogs: 5,
  album: [person("Ana", "producer"), person("Jo", "performer", "Drums"), person("Ana", "performer", "electric guitar")],
  songs: [{ recording: one, people: [person("Lu", "performer", "cello"), person("Kim", "mixer")] }, { recording: two, people: [person("Lu", "performer", "cello"), person("Jo", "composer")] }],
};

void test("each person is named once, who made the music before who recorded it", () => {
  assert.deepEqual(takers(said).map((t) => [t.name, t.did.join(", "), t.songs]), [
    ["Jo", "composer, drums", undefined],
    ["Ana", "producer, electric guitar", undefined],
    ["Lu", "cello", 2],
    ["Kim", "mixer", 1],
  ]);
});

void test("a song has its own people and the album's", () => {
  assert.deepEqual(takers(said, one).map((t) => [t.name, t.songs]), [["Lu", undefined], ["Ana", undefined], ["Jo", undefined], ["Kim", undefined]]);
});

void test("a role says what it leaves out", () => {
  assert.deepEqual([deed(person("A", "engineer", "recording")), deed(person("A", "performer")), deed(person("A", "dj_mixer"))], ["engineer (recording)", "performer", "DJ mix"]);
});
