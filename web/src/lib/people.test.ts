import { expect, test } from "vitest";
import type { Schemas } from "./api/client";
import { deed, takers } from "./people";

const person = (name: string, role: Schemas["PersonDto"]["role"], what: string | null = null): Schemas["PersonDto"] => ({ artist: null, name, credited_as: null, role, what });
const one = "00000000-0000-0000-0000-000000000001" as Schemas["RecordingUid"];
const two = "00000000-0000-0000-0000-000000000002" as Schemas["RecordingUid"];
const said: Schemas["AlbumPeopleDto"] = {
  discogs: 5,
  album: [person("Ana", "producer"), person("Jo", "performer", "Drums"), person("Ana", "performer", "electric guitar")],
  songs: [{ recording: one, people: [person("Lu", "performer", "cello"), person("Kim", "mixer")] }, { recording: two, people: [person("Lu", "performer", "cello"), person("Jo", "composer")] }],
};

test("each person is named once, who made the music before who recorded it", () => {
  expect(takers(said).map((t) => [t.name, t.did.join(", "), t.songs])).toEqual([
    ["Jo", "composer, drums", undefined],
    ["Ana", "producer, electric guitar", undefined],
    ["Lu", "cello", 2],
    ["Kim", "mixer", 1],
  ]);
});

test("a song has its own people and the album's", () => {
  expect(takers(said, one).map((t) => [t.name, t.songs])).toEqual([["Lu", undefined], ["Jo", undefined], ["Ana", undefined], ["Kim", undefined]]);
});

test("a role says what it leaves out", () => {
  expect([deed(person("A", "engineer", "recording")), deed(person("A", "performer")), deed(person("A", "dj_mixer"))]).toEqual(["engineer (recording)", "performer", "DJ mix"]);
});
