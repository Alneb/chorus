// Which questions of Tidy up are alike. `npm test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import type { Schemas } from "./api/client";
import { advice, alike, asks, compare, does, type Asked } from "./questions.ts";

type Review = Pick<Schemas["ReviewDto"], "kind" | "evidence">;
const review = (kind: Review["kind"], ...evidence: Review["evidence"]): Review => ({ kind, evidence });
const length = (delta_ms: number): Review["evidence"][number] => ({ kind: "duration", delta_ms });

void test("questions are put together by why they are asked", () => {
  const groups = alike([
    review("merge_recordings", length(4900)),
    review("merge_recordings", length(300)),
    review("merge_recordings", length(-3100)),
    review("merge_recordings"),
    review("merge_recordings", length(300), { kind: "live_album" }),
    review("match_mb", { kind: "tracks", agreeing: 9, of: 9 }),
    review("match_mb", { kind: "tracks", agreeing: 5, of: 9 }),
    review("merge_artists", { kind: "mbid", value: "x" }),
    review("merge_artists", { kind: "text", core: "losfaroles" }),
  ]);
  assert.deepEqual(groups.map((g) => [g.key, g.items.length]), [["song-length", 2], ["song-code", 1], ["song-unknown", 1], ["song-live", 1], ["album-every", 1], ["album-some", 1], ["artist-id", 1], ["artist-spelling", 1]]);
});

void test("files without tags are put together by who knows them", () => {
  const claim = (source: Schemas["Source"]): Review["evidence"][number] => ({ kind: "claim", source, value: "Tide — Ana Ruiz" });
  const groups = alike([
    review("identify_file", length(300), claim("musicbrainz")),
    review("identify_file", length(300), claim("musicbrainz"), claim("catalogue")),
    review("identify_file", claim("acoustid"), claim("musicbrainz")),
  ]);
  assert.deepEqual(groups.map((g) => g.key), ["file-one", "file-several", "file-sound"]);
});

void test("nothing a person reads names an internal code", () => {
  const kinds: Review["kind"][] = ["merge_recordings", "merge_releases", "group_editions", "merge_artists", "match_mb", "identify_file"];
  for (const k of kinds) {
    const [g] = alike([review(k)]);
    const { ask, yes, no } = asks(k);
    const words = [ask, yes, no, g?.title ?? "", g?.why ?? ""].join(" ");
    assert.doesNotMatch(words, /\bmb\b|_|isrc/i, k);
  }
});

void test("what differs comes first, what is equal is only named, what nobody knows is left out", () => {
  const a = { title: "Starless", artist: "King Crimson", length: "12:18", format: "FLAC" };
  const b = { title: "Starless", artist: "King Crimson", length: "12:24", folder: "Sync/Red" };
  assert.deepEqual(compare(a, b), {
    differ: [{ name: "Length", sides: ["12:18", "12:24"] }, { name: "Format", sides: ["FLAC", ""] }, { name: "Folder", sides: ["", "Sync/Red"] }],
    same: ["name", "artist"],
  });
  assert.deepEqual(compare({}, {}), { differ: [], same: [] });
});

void test("every question that can be answered says what a yes does", () => {
  for (const kind of ["merge_recordings", "merge_releases", "group_editions", "merge_artists", "match_mb", "identify_file"] as const) assert.notEqual(does(kind), "");
});

void test("an answer is suggested only where what is known gives one", () => {
  const side = (title: string, artist: string | null, count: number): Asked["sides"][number] => ({ now: { title, artist, count } });
  const verdict = (kind: Asked["kind"], sides: Asked["sides"], evidence: Asked["evidence"] = [], album?: [string, number]): string | undefined => advice({
    kind, sides, evidence,
    candidates: album === undefined ? [] : [{ title: album[0], tracks: album[1] }],
  })?.verdict;
  assert.equal(verdict("merge_artists", [side("Los Fároles", null, 3), side("Los Faroles", null, 1)]), "accept");
  assert.equal(verdict("merge_artists", [side("加藤花", null, 3), side("Hana Kato", null, 1)]), undefined);
  assert.equal(verdict("merge_artists", [side("加藤花", null, 3), side("Hana Kato", null, 1)], [{ kind: "mbid", value: "x" }]), "accept");
  assert.equal(verdict("merge_recordings", [side("Tide", "Ana Ruiz", 1), side("Tide", "Ana Ruiz with The Harbour Orchestra", 1)]), "reject");
  assert.equal(verdict("merge_recordings", [side("Tide", "Ana Ruiz", 1), side("Tide", "Ana Ruiz", 1)]), undefined, "listen to both");
  assert.equal(verdict("group_editions", [side("Harbour", "Ana Ruiz", 1), side("Harbour", "Ana Ruiz", 12)]), "reject");
  const best = [side("The Best of Ana", "Ana Ruiz", 9)];
  assert.equal(verdict("match_mb", best, [{ kind: "tracks", agreeing: 6, of: 9 }], ["Harbour", 12]), "reject");
  assert.equal(verdict("match_mb", best, [{ kind: "tracks", agreeing: 3, of: 3 }], ["Harbour", 12]), "reject");
  assert.equal(verdict("match_mb", best, [{ kind: "tracks", agreeing: 9, of: 9 }], ["Harbour", 9]), undefined);
  assert.equal(verdict("match_mb", best, [{ kind: "tracks", agreeing: 6, of: 9 }], ["The Best Of Ana", 9]), undefined);
});
