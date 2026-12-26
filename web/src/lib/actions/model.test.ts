// The one action model: which actions each thing has, and when. `npm test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import type { Schemas } from "../api/client";
import type { Playlist, Track } from "../data";
import { ACTIONS, actionsFor, awayWords, keyAction, partsOf, subjectName, whoOf, type Can, type Place, type Subject } from "./model.ts";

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

void test("one song has the full song menu: what is done often first, the rest behind one line", () => {
  const got = partsOf(actionsFor(songs([song(1)]), anybody), "songs");
  assert.deepEqual(got.map((p) => [p.section, p.folded, p.actions]), [
    ["quick", false, ["love", "playNext", "enqueue", "addToPlaylist"]],
    ["main", false, ["rate", "mix", "goSong", "goAlbum", "goArtist", "saveFile"]],
    ["never", false, ["hide", "refuse"]],
    ["more", true, ["play", "copySongs", "copyLink"]],
  ]);
  assert.ok(actionsFor(songs([song(1)]), { ...anybody, hated: true }).includes("hate"), "taken back where it is so");
  const inApp = partsOf(actionsFor(songs([song(1)]), { ...anybody, kept: false }), "songs");
  assert.ok(inApp.find((p) => p.section === "main")?.actions.includes("keepHere") === true);
  assert.ok(inApp.find((p) => p.section === "more")?.actions.includes("saveFile") === true, "one line of the two is enough");
});

void test("one or two seldom ones aren't hidden behind a line, and no menu is long", () => {
  const album: Subject = { kind: "album", album: { id: id("a1"), name: "A", artist: "B" } };
  assert.equal(partsOf(actionsFor(album, anybody), "album").find((p) => p.section === "never")?.folded, false);
  const all: Can = { curate: true, ownable: true, link: true, kept: false, give: true, paste: true };
  const place: Place = { in: "playlist", playlist: list(), entries: [e("e1")], up: e("e0"), down: null };
  for (const s of [songs([song(1)], place), songs([song(1), song(2)]), album, { kind: "artist", artist: { id: id("p1"), name: "B" } }, { kind: "playlist", playlist: list({ kind: "smart" }) }] satisfies Subject[]) {
    const lines = partsOf(actionsFor(s, all), s.kind).filter((p) => p.section !== "quick").reduce((n, p) => n + (p.folded ? 1 : p.actions.length), 0);
    assert.ok(lines <= 11, `${s.kind}: ${String(lines)}`);
  }
});

void test("any song offers never to play it, or its artist, again, wherever it is", () => {
  const listen = { id: id<Schemas["ListenUid"]>("x1"), title: "Song 1" };
  const places: Place[] = [{ in: "list" }, { in: "playing" }, { in: "queue", entries: [q(7)], queued: false }, { in: "playlist", playlist: list(), entries: [e("e1")] }, { in: "listen", listen }];
  for (const place of places) {
    const never = partsOf(actionsFor(songs([song(1)], place), { ...anybody, noFiles: true }), "songs").find((p) => p.section === "never");
    assert.deepEqual(never, { section: "never", actions: ["hide", "refuse"], folded: false }, place.in);
  }
});

void test("who is turned away is named: the artist, or each of a song’s", () => {
  assert.deepEqual(whoOf(songs([song(1)])), [{ id: "p1", name: "Someone", main: true }]);
  assert.deepEqual(whoOf(songs([song(1, false)])), []);
  const duet: Track = { ...song(1), artist: "Someone feat. Another", artists: [{ id: id("p1"), name: "Someone" }, { id: id("p2"), name: "Another" }] };
  assert.deepEqual(whoOf(songs([duet])).map((w) => [w.name, w.main]), [["Someone", true], ["Another", false]]);
  assert.equal(awayWords("Someone", "them", false).label, "Never play Someone again");
  assert.equal(awayWords("Someone", "them", true).label, "Play Someone again");
  assert.match(awayWords("Another", "guest", false).note ?? "", /guest/);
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
  assert.ok(own.includes("pin") && theirs.includes("pin") && !own.includes("unpin"), "each person pins for themselves");
  const pinned = actionsFor({ kind: "playlist", playlist: list({ access: "viewer", pinned: true }) }, anybody);
  assert.ok(pinned.includes("unpin") && !pinned.includes("pin"));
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
