// The one action model: which actions each thing has, and when. `npm test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import type { Schemas } from "../api/client";
import type { Playlist, Track } from "../data";
import { ACTIONS, actionsFor, keyAction, startsSection, subjectName, type Can, type Place, type Subject } from "./model.ts";

/** Ids are branded strings; any string will do here. */
// eslint-disable-next-line @typescript-eslint/no-unnecessary-type-parameters -- the caller names the kind
const isId = <U extends string>(s: string): s is U => s !== "";
// eslint-disable-next-line @typescript-eslint/no-unnecessary-type-parameters -- the caller names the kind
function id<U extends string>(s: string): U {
  assert.ok(isId<U>(s));
  return s;
}

const song = (n: number, artist = true): Track => ({
  id: id(`t${String(n)}`), recording: id(`r${String(n)}`), title: `Song ${String(n)}`, album: "Album", album_id: id("a1"),
  artist: "Someone", artist_id: artist ? id("p1") : null, codec: "flac",
});

const list = (over: Partial<Playlist> = {}): Playlist => ({
  id: id("l1"), name: "Mine", access: "owner", kind: "static", entries: 3, owner: "me", revision: 1, unresolved: 0, updated_at: 0, ...over,
});

const e = (s: string): Schemas["PlaylistEntryUid"] => id(s);
const q = (n: number): Schemas["EntryId"] => { assert.ok(isEntry(n)); return n; };
const isEntry = (n: number): n is Schemas["EntryId"] => n >= 0;
const anybody: Can = { curate: false, ownable: false, link: true };
const songs = (tracks: Track[], place: Place = { in: "list" }): Subject => ({ kind: "songs", tracks, place });

void test("one song has the full song menu, in sections", () => {
  const got = actionsFor(songs([song(1)]), anybody);
  assert.deepEqual(got, ["love", "playNext", "enqueue", "addToPlaylist", "play", "mix", "refuseArtist", "hide", "goAlbum", "goArtist", "goSong", "hate", "rate", "copySongs", "copyLink", "saveFile"]);
  assert.equal(startsSection(got, got.indexOf("play"), "songs"), true);
  assert.equal(startsSection(got, got.indexOf("playNext"), "songs"), false);
});

void test("many songs: no per-song actions, but shuffle", () => {
  const got = actionsFor(songs([song(1), song(2)]), anybody);
  assert.ok(got.includes("shuffle"));
  for (const one of ["mix", "hate", "rate", "goSong", "goAlbum", "goArtist", "copyLink", "correct"] as const) assert.ok(!got.includes(one), one);
});

void test("no songs, no menu", () => {
  assert.deepEqual(actionsFor(songs([]), anybody), []);
});

void test("go to artist only when the song has one", () => {
  assert.ok(!actionsFor(songs([song(1, false)]), anybody).includes("goArtist"));
});

void test("download and correct follow what the person may do, not the kind of row", () => {
  const got = actionsFor(songs([song(1)]), { curate: true, ownable: true, link: false });
  assert.ok(got.includes("download"));
  assert.ok(got.includes("correct"));
  assert.ok(!got.includes("copyLink"));
});

void test("a guest is offered nothing to do with files", () => {
  const all = (can: Can): string[] => [list(), { ...list(), kind: "smart" as const }].flatMap((playlist) => actionsFor({ kind: "playlist", playlist }, can));
  const album: Subject = { kind: "album", album: { id: id("a1"), name: "Album", artist: "Someone" } };
  assert.ok(actionsFor(album, anybody).includes("saveFiles") && all(anybody).includes("saveFiles"));
  for (const got of [actionsFor(album, { ...anybody, noFiles: true }), all({ ...anybody, noFiles: true })]) {
    assert.ok(!got.some((a) => ["saveFiles", "whichFiles", "download", "editTags", "correct"].includes(a)), got.join());
    assert.ok(got.includes("copyLink"));
  }
});

void test("only who may put songs into another library is offered it", () => {
  const all: Subject[] = [songs([song(1)]), { kind: "album", album: { id: id("a1"), name: "Album", artist: "Someone" } }, { kind: "playlist", playlist: list() }];
  for (const s of all) {
    assert.ok(actionsFor(s, { ...anybody, give: true }).includes("give"), s.kind);
    assert.ok(!actionsFor(s, anybody).includes("give"), s.kind);
  }
});

void test("a playlist's own rows can be removed and moved only where the move means something", () => {
  const p = list();
  const first: Place = { in: "playlist", playlist: p, entries: [e("e1")], down: e("e3") };
  const got = actionsFor(songs([song(1)], first), anybody);
  assert.ok(got.includes("removeFromPlaylist"));
  assert.ok(got.includes("moveDown"));
  assert.ok(!got.includes("moveUp"));
  const theirs: Place = { in: "playlist", playlist: list({ access: "viewer" }), entries: [e("e1")], up: e("e0") };
  assert.ok(!actionsFor(songs([song(1)], theirs), anybody).includes("removeFromPlaylist"));
  const smart: Place = { in: "playlist", playlist: list({ kind: "smart" }), entries: [e("e1")] };
  assert.ok(!actionsFor(songs([song(1)], smart), anybody).includes("removeFromPlaylist"));
});

void test("the queue: what the list brings can be moved into the user's queue", () => {
  const rest: Place = { in: "queue", entries: [q(7)], queued: false };
  const got = actionsFor(songs([song(1)], rest), anybody);
  assert.ok(got.includes("moveIntoQueue"));
  assert.ok(got.includes("removeFromQueue"));
  const mine: Place = { in: "queue", entries: [q(7)], queued: true, up: q(6) };
  assert.ok(!actionsFor(songs([song(1)], mine), anybody).includes("moveIntoQueue"));
});

void test("songs are copied from anywhere and pasted where songs can be added", () => {
  assert.ok(actionsFor(songs([song(1), song(2)], { in: "list" }), anybody).includes("copySongs"));
  assert.ok(!actionsFor({ kind: "playlist", playlist: list() }, anybody).includes("pasteSongs"), "nothing copied");
  assert.ok(actionsFor({ kind: "playlist", playlist: list() }, { ...anybody, paste: true }).includes("pasteSongs"));
  assert.ok(!actionsFor({ kind: "playlist", playlist: list({ access: "viewer" }) }, { ...anybody, paste: true }).includes("pasteSongs"));
});

void test("a listen is a song with one more action", () => {
  const got = actionsFor(songs([song(1)], { in: "listen", listen: { id: id("x1"), title: "Song 1" } }), anybody);
  assert.ok(got.includes("deleteListen"));
  assert.equal(got.at(-1), "deleteListen");
});

void test("albums and artists have the play actions and their marks", () => {
  const a = actionsFor({ kind: "album", album: { id: id("a1"), name: "A", artist: "B", artist_id: id("p1") } }, anybody);
  for (const x of ["play", "shuffle", "mix", "playNext", "enqueue", "addToPlaylist", "love", "rate", "hide", "goArtist", "copyLink", "saveFiles"] as const) assert.ok(a.includes(x), x);
  assert.ok(!a.includes("hate"));
  assert.ok(a.includes("want"));
  const p = actionsFor({ kind: "artist", artist: { id: id("p1"), name: "B" } }, anybody);
  assert.ok(!p.includes("goArtist"));
  assert.ok(p.includes("enqueue") && p.includes("wantNew"));
  assert.ok(!p.includes("saveFiles"), "an artist has no archive");
  assert.ok(p.includes("refuse") && !a.includes("refuse"), "an artist is hated, an album is not");
});

void test("a playlist: its owner manages it, others may copy it", () => {
  const own = actionsFor({ kind: "playlist", playlist: list() }, anybody);
  for (const x of ["rename", "sharePlaylist", "putInFolder", "deletePlaylist", "undoChange", "saveCopy"] as const) assert.ok(own.includes(x), x);
  assert.equal(own.at(-1), "deletePlaylist");
  const theirs = actionsFor({ kind: "playlist", playlist: list({ access: "viewer" }) }, anybody);
  assert.deepEqual(theirs.filter((x) => ["rename", "deletePlaylist", "undoChange"].includes(x)), []);
  assert.ok(theirs.includes("saveCopy"));
  assert.ok(own.includes("onListenBrainz") && !theirs.includes("onListenBrainz"));
  const followed = actionsFor({ kind: "playlist", playlist: list({ kind: "external", follows: { address: "https://listenbrainz.org/playlist/x", gone: false } }) }, anybody);
  assert.deepEqual(followed.filter((x) => ["onListenBrainz", "undoChange", "saveCopy", "deletePlaylist"].includes(x)), ["saveCopy", "deletePlaylist"], "it comes from there");
  assert.ok(!own.includes("editRules"));
  const smart = actionsFor({ kind: "playlist", playlist: list({ kind: "smart" }) }, anybody);
  assert.ok(smart.includes("editRules") && !smart.includes("undoChange"));
});

void test("keys do what the menu offers there, nothing else", () => {
  const p: Place = { in: "playlist", playlist: list(), entries: [e("e1")] };
  assert.equal(keyAction("Delete", songs([song(1)], p), anybody), "removeFromPlaylist");
  assert.equal(keyAction("Delete", songs([song(1)]), anybody), undefined);
  assert.equal(keyAction("Enter", songs([song(1)]), anybody), "play");
});

void test("every action that asks something says so with an ellipsis", () => {
  for (const [name, spec] of Object.entries(ACTIONS)) {
    assert.equal(spec.label.endsWith("…"), "asks" in spec, name);
  }
});

void test("a listen nobody linked yet: play it (looked up), say which song, delete", () => {
  const got = actionsFor({ kind: "listen", listen: { id: id("x1"), title: "Song", key: "k" } }, anybody);
  assert.deepEqual(got, ["play", "identify", "deleteListen"]);
});

void test("a menu's heading names what it is about", () => {
  const one = song(1);
  assert.equal(subjectName({ kind: "songs", tracks: [one], place: { in: "playing" } }), "Song 1");
  assert.equal(subjectName({ kind: "songs", tracks: [one, one, one], place: { in: "playing" } }), "3 songs");
  assert.equal(subjectName({ kind: "playlist", playlist: list({ name: "Road" }) }), "Road");
});

void test("songs are kept on the device where there is one, and let go when they all are", () => {
  const menu = (kept?: boolean): string[] => actionsFor(songs([song(1), song(2)]), kept === undefined ? anybody : { ...anybody, kept }).filter((a) => a.endsWith("Here"));
  assert.deepEqual([menu(), menu(false), menu(true)], [[], ["keepHere"], ["dropHere"]]);
});

void test("a whole album, artist or playlist is downloaded from its menu, by who may ask for files", () => {
  const all: Subject[] = [
    { kind: "album", album: { id: id("a1"), name: "A", artist: "B" } },
    { kind: "artist", artist: { id: id("p1"), name: "B" } },
    { kind: "playlist", playlist: list() },
  ];
  for (const s of all) {
    const having = (more: Partial<Can>): string[] => actionsFor(s, { ...anybody, ownable: false, ...more }).filter((a) => a === "download" || a.endsWith("Here"));
    assert.deepEqual([having({}), having({ ownable: true }), having({ kept: false }), having({ kept: true })], [[], ["download"], ["keepHere"], ["dropHere"]], s.kind);
    assert.equal(actionsFor(s, { ...anybody, ownable: true }).includes("downloadAll"), s.kind === "artist");
  }
});

void test("a song here can be saved as its file, one that streams or a guest's can't", () => {
  const saves = (track: Track, can: Can): boolean => actionsFor(songs([track]), can).includes("saveFile");
  assert.ok(saves(song(1), anybody));
  assert.ok(!saves({ ...song(1), streamed: "youtube" }, anybody));
  assert.ok(!saves(song(1), { ...anybody, noFiles: true }));
});
