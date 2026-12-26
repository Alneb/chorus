// Doing what lib/actions/model.ts offers: the one place menu actions touch the player, the server and
// the router. `openMenu` is what the "…" button, a right click, a long press and the menu key call.
import { ACTIONS, actionsFor, awayWords, FOLDED, partsOf, specOf, subjectName, whoOf, type Action, type Can, type Subject } from "../actions/model";
import { inApp } from "../app";
import { apps } from "../apps.svelte";
import { drop, ruleFor, rules, WISHES, wish, type Target as RuleTarget, type Wish } from "../copyRules";
import { changes } from "../changes.svelte";
import { clip } from "../clip.svelte";
import { curation } from "../curation.svelte";
import { album, artistSongs, edition, fullAlbum, learn, must, playlist, profile, Refused, startRadio, startRadioAmong, type Track } from "../data";
import { downloading } from "../downloading.svelte";
import { coming, download, ownable } from "../downloads";
import { copyText } from "../copied";
import { count } from "../format";
import { api, type Schemas } from "../api/client";
import { downloadAlbum, gathered, placed } from "../found";
import { identify, itIsRight } from "../listening";
import { marks, type Target } from "../marks.svelte";
import { notices, type Offer } from "../notices.svelte";
import { turned } from "../undoing";
import { giving } from "../giving.svelte";
import { offline, type PinKind } from "../offline.svelte";
import { player, type Shuffler, type Source } from "../player";
import { begun } from "../player/latest";
import { add, create, createSmart, move, pin, remove } from "../playlists";
import { saveFrom } from "../saveFrom";
import { FIRST } from "../smart";
import { href, router, type Route } from "../router.svelte";
import { adding } from "./adding.svelte";
import { ask } from "./ask.svelte";
import { bringing } from "./bringing.svelte";
import { downloadCatalogue } from "./catalogue";
import { menu, type About, type Item, type Place } from "./menu.svelte";
import { askCopy, askErase, askFollow, askLikeAll, askName, chooseFolder, chooseUndo } from "./playlistActs";
import { keeping, ruling, sharing } from "./sharing.svelte";
import { tagging } from "../tagging.svelte";
import { standing } from "../standing.svelte";
import { follow, want } from "../wanted";

export type { Subject } from "../actions/model";
import { deviceLabel, deviceOrder } from "./devices";
import { sleepItem } from "./sleep.svelte";

/** Ask for a name and make a playlist, with these songs in it. */
export async function newPlaylist(tracks: readonly Track[] = [], title = "New playlist", called = "My playlist"): Promise<void> {
  const name = await ask.name({ title, action: tracks.length === 0 ? "Create" : `Create with ${count(tracks.length, "song")}`, name: called });
  if (name === undefined) return;
  const made = await create(name, tracks);
  if (tracks.length === 0) router.go({ page: "playlist", id: made.id });
}

/** Ask for a name and make a smart playlist, with its rules open. */
export async function newSmartPlaylist(): Promise<void> {
  const name = await ask.name({ title: "New smart playlist", text: "Rules fill it, and it follows your library and what you play.", action: "Create", name: "My smart playlist" });
  if (name === undefined) return;
  const made = await createSmart(name, FIRST);
  ruling.open = made.id;
  router.go({ page: "playlist", id: made.id });
}

/** A playlist, a smart one or somebody's at ListenBrainz. */
export function choosePlaylistKind(e: MouseEvent): void {
  menu.open(e, NEW_LISTS);
}

export const NEW_LISTS: Item[] = [
  { label: "New playlist…", icon: "list", act: (): void => { notices.attempt(newPlaylist()); } },
  { label: "New smart playlist…", icon: "settings", act: (): void => { notices.attempt(newSmartPlaylist()); } },
  { label: "Import playlists…", note: "From Spotify, YouTube and others", icon: "get", act: (): void => { bringing.open = true; } },
  { label: "Follow a ListenBrainz playlist…", icon: "link", act: (): void => { notices.attempt(askFollow()); } },
];

/** Which files of this artist or album play, when a song has several. */
async function chooseCopies(e: MouseEvent, target: RuleTarget): Promise<void> {
  const now = ruleFor(await rules(), target);
  const set = (w: Wish | undefined): void => {
    notices.attempt((async () => {
      if (w !== undefined) await wish(target, w);
      else if (now !== undefined) await drop(now);
      changes.saw("library");
    })());
  };
  menu.open(e, [
    { label: "As for everything else", checked: now === undefined, act: () => { set(undefined); } },
    ...WISHES.map(([w, label]): Item => ({ label, checked: now?.prefer === w, act: () => { set(w); } })),
  ], "Which files play");
}

export const SHUFFLERS: readonly (readonly [Shuffler, string])[] = [
  ["spread", "Balanced"],
  ["weighted", "Favourites"],
  ["forgotten", "Not heard in a long time"],
  ["unplayed", "Never played"],
  ["pure", "Fully random"],
];

/** How to shuffle, on a right click of the shuffle button. */
export function shuffleMenu(e: MouseEvent): void {
  menu.open(e, SHUFFLERS.map(([how, label]) => ({ label, checked: how === player.shuffler, act: () => { player.setShuffler(how); } })), "How to shuffle");
}

/** Where the music plays: this device first, the chosen one ticked. */
export function pickDevice(e: MouseEvent): void {
  const all = deviceOrder(player.devices);
  const items: Item[] = all.map((d) => ({
    label: deviceLabel(d),
    icon: "device",
    checked: d.chosen,
    act: () => { player.transfer(d.id); },
  }));
  if (all.every((d) => d.here) && apps.ready.length === 0) {
    items.push({ label: "Open chorus on another phone or computer to play there", split: true, act: () => undefined });
  }
  for (const a of apps.ready) {
    items.push({ label: a.name, icon: "device", act: () => { notices.attempt(apps.hand(a.device)); } });
  }
  // They play something already: that opens, with what can be done with it.
  for (const [i, a] of apps.list.entries()) {
    items.push({ label: `${a.name}: ${a.title}${a.playing ? "" : " (paused)"}`, icon: "info", split: i === 0, act: () => { apps.open = true; } });
  }
  menu.open(e, items, "Play on");
}

/** What is kept on this device when all of it is: an album in every edition. */
function pinOf(s: Subject, of: Target | undefined): [PinKind, string] | undefined {
  if (s.kind === "album") return of === undefined ? undefined : ["album", of.id];
  if (s.kind === "artist") return ["artist", s.artist.id];
  return s.kind === "playlist" ? ["playlist", s.playlist.id] : undefined;
}

/** What the model needs to know beyond the subject. */
export function can(s: Subject, of?: Target): Can {
  const pin = pinOf(s, of);
  const kept = !offline.available ? undefined : s.kind === "songs" ? s.tracks.every((t) => offline.kept("track", t.id)) : pin === undefined ? undefined : offline.kept(...pin);
  const mayOwn = s.kind === "songs" ? ownable(s.tracks).length > 0 : s.kind !== "listen" && curation.adds && !downloading.readOnly;
  return { ...(kept === undefined ? {} : { kept }), curate: curation.allowed, ownable: mayOwn, noFiles: standing.guest, hated: of?.kind === "recording" && marks.hated(of), coming: s.kind === "songs" && coming(s.tracks), give: giving.can, link: !inApp, paste: clip.tracks.length > 0 };
}

/** The thing loves, stars and "keep out" are on; an album's are on all its editions. */
async function target(s: Subject): Promise<Target | undefined> {
  if (s.kind === "songs") return s.tracks.length === 1 && s.tracks[0] !== undefined ? { kind: "recording", id: s.tracks[0].recording } : undefined;
  if (s.kind === "album") return { kind: "release_group", id: (await edition(s.album.id)).edition.group };
  if (s.kind === "artist") return { kind: "artist", id: s.artist.id };
  return undefined;
}

/** Every song of an artist that is here, album by album; of one with no file here, what they are known for. */
async function artistTracks(id: Extract<Subject, { kind: "artist" }>["artist"]["id"]): Promise<Track[]> {
  const editions = (await profile(id)).groups.flatMap((g) => (g.owned === true && g.default_edition !== null && g.default_edition !== undefined ? [g.default_edition] : []));
  if (editions.length === 0) return gathered((await artistSongs(`chorus:${id}`)).songs);
  return (await Promise.all(editions.map((e) => album(e)))).flatMap((p) => p.tracks);
}

/**
 * The song a listen known by its words is: a sure find is kept for every listen with these words;
 * otherwise the best guess, with a notice to confirm it.
 */
async function listenTrack(l: Extract<Subject, { kind: "listen" }>["listen"]): Promise<Track[]> {
  const { track, offers } = await identify(l.key);
  if (track !== null && track !== undefined) return [track];
  const best = offers[0]?.hit;
  if (best === null || best === undefined) {
    notices.say(`“${l.title}” wasn’t found on the streaming services.`);
    return [];
  }
  const guess = await placed(best);
  notices.say(`The best guess: “${guess.title}” by ${guess.artist}.`, itIsRight(l.key, guess));
  return [guess];
}

/** The songs it stands for, in their order. */
async function tracksOf(s: Subject): Promise<readonly Track[]> {
  const got = s.kind === "songs" ? s.tracks
    : s.kind === "listen" ? await listenTrack(s.listen)
    : s.kind === "album" ? (await album(s.album.id)).tracks
    : s.kind === "artist" ? await artistTracks(s.artist.id)
    : (await playlist(s.playlist.id)).entries.flatMap((e) => (e.track ? [e.track] : []));
  learn(got);
  return got;
}

function sourceOf(s: Subject): Source {
  if (s.kind === "album") return { kind: "album", id: s.album.id };
  if (s.kind === "artist") return { kind: "artist", id: s.artist.id };
  if (s.kind === "playlist") return { kind: "playlist", id: s.playlist.id };
  return { kind: "tracks" };
}

function routeOf(s: Subject): Route | undefined {
  if (s.kind === "album") return { page: "album", id: s.album.id };
  if (s.kind === "artist") return { page: "artist", id: s.artist.id };
  if (s.kind === "playlist") return { page: "playlist", id: s.playlist.id };
  if (s.kind === "listen") return undefined;
  const one = s.tracks.length === 1 ? s.tracks[0] : undefined;
  return one === undefined ? undefined : { page: "song", id: one.recording };
}

/** The original files of an album or a playlist in one ZIP, which the browser downloads by itself. */
async function saveFiles(s: Subject): Promise<void> {
  if (s.kind !== "album" && s.kind !== "playlist") return;
  // Asked first: a download that fails says nothing of why.
  const asked = s.kind === "album"
    ? await api.GET("/api/library/albums/{id}/archive", { params: { path: { id: s.album.id } }, parseAs: "stream" })
    : await api.GET("/api/playlists/{id}/archive", { params: { path: { id: s.playlist.id } }, parseAs: "stream" });
  await asked.response.body?.cancel().catch(() => undefined);
  if (!asked.response.ok) {
    notices.say(asked.response.status === 404 ? "None of its songs is a file on the server yet." : "The server can't send them now.");
    return;
  }
  saveFrom(asked.response.url);
}

const ENDINGS: Partial<Record<Track["codec"], string>> = { vorbis: "ogg", aac: "m4a", alac: "m4a", wavpack: "wv", wma_lossless: "wma", other: "audio" };

/** The file of a song as it is on the server, which the browser downloads by itself. */
async function saveFile(t: Track): Promise<void> {
  const url = t.stream_url;
  const none = "Its file isn’t on the server.";
  if (url === null || url === undefined) { notices.say(none); return; }
  const from = `${url}${url.includes("?") ? "&" : "?"}format=raw`;
  // Asked first: a download that fails says nothing of why.
  const asked = await fetch(from, { headers: { Range: "bytes=0-0" } });
  await asked.body?.cancel().catch(() => undefined);
  if (!asked.ok) { notices.say(asked.status === 404 ? none : "The server can't send it now."); return; }
  saveFrom(from, `${t.artist} - ${t.title}`.replace(/[\\/:*?"<>|]/gu, "_") + `.${ENDINGS[t.codec] ?? t.codec}`);
}

async function copyLink(s: Subject): Promise<void> {
  const to = routeOf(s);
  if (to !== undefined) await copyAddress(to);
}

export async function copyAddress(to: Route): Promise<void> {
  await copyText(new URL(href(to), location.origin).href);
  notices.say("Link copied");
}

async function deleteListen(l: Pick<Schemas["ListenDto"], "id" | "title">, gone: (() => void) | undefined): Promise<void> {
  const text = `“${l.title}” goes from your history, and from the scrobbling services that allow it.`;
  if (!(await ask.sure({ title: "Delete this listen?", text, action: "Delete" }))) return;
  const done = must(await api.DELETE("/api/listens/{id}", { params: { path: { id: l.id } } }));
  gone?.();
  changes.saw("history");
  if (done.kept_at.length > 0) notices.say("Last.fm can't delete it: take it out there by hand.");
}

/** Love them all, or (when all are loved already) none of them. */
function loveAll(tracks: readonly Track[]): void {
  const songs = tracks.map((t): Target => ({ kind: "recording", id: t.recording }));
  const { on, changed } = turned(songs, marks.loved);
  for (const t of changed) marks.love(t, on);
  if (songs.length > 1) notices.say(on ? `Loved ${count(changed.length, "song")}` : `No longer loved: ${count(changed.length, "song")}`, back(() => { for (const t of changed) marks.love(t, !on); }));
}

const back = (act: () => void): Offer => ({ label: "Undo", act: () => { act(); return Promise.resolve(); } });

/** What makes a song or an artist go away is said, and can be taken back: nothing else shows it. */
function hate(t: Extract<Target, { kind: "recording" }>): void {
  const [on, loved] = [!marks.hated(t), marks.loved(t)];
  marks.hate(t, on);
  if (on) notices.say("Hated", back(() => { if (loved) marks.love(t, true); else marks.hate(t, false); }));
}
function turnAway(t: Target, name: string, on: boolean): void {
  marks.turnAway(t, on);
  notices.say(on ? `${name} won’t play again unless you pick ${t.kind === "artist" ? "them" : "it"}.` : `${name} can play again.`, back(() => { marks.turnAway(t, !on); }));
}
const turnedAway = (t: Target, name: string) => (): void => { turnAway(t, name, !marks.away(t)); };

/** To the artist of a song by one; of a song by several, the line that asks which one. */
function artistItem(s: Subject): Item | undefined {
  const lines = whoOf(s).map((who): Item => ({ label: who.name, icon: "artists", act: () => { router.go({ page: "artist", id: who.id }); } }));
  return lines.length < 2 ? undefined : { label: "Go to one of its artists…", note: lines.map((l) => l.label).join(", "), icon: "artists", opens: lines, act: () => undefined };
}

/** An artist's line; of a song by several, the line that asks which one. */
function refuseItem(s: Subject): Item {
  const lines = whoOf(s).map((who): Item => {
    const of = { kind: "artist", id: who.id } as const;
    return { ...awayWords(who.name, who.main ? "them" : "guest", marks.away(of)), icon: "noArtist", act: turnedAway(of, who.name) };
  });
  const [first] = lines;
  if (lines.length === 1 && first !== undefined) return first;
  return { label: "Never play one of its artists again…", note: whoOf(s).map((w) => w.name).join(", "), icon: "noArtist", opens: lines, act: () => undefined };
}

/** Keep these songs on this device, or no longer (those of a kept album or playlist stay). */
async function keep(tracks: readonly Track[], on: boolean): Promise<void> {
  const what = tracks.length === 1 ? (tracks[0]?.title ?? "") : count(tracks.length, "song");
  notices.say(on ? `Downloading to this device: ${what}` : `Removed from this device: ${what}`);
  await Promise.all(tracks.map((t) => offline.keep("track", t.id, on)));
}

/** Have the server fetch all of it that only streams; of an album also the songs nobody played yet. */
async function own(s: Subject): Promise<void> {
  const full = s.kind === "album" ? fullAlbum(`chorus:${s.album.id}`) : undefined;
  const at = (await full?.catch(() => undefined))?.at;
  if (at !== undefined) {
    await downloadAlbum(at);
    return;
  }
  const missing = ownable(await tracksOf(s));
  // Without the album's list nobody knows whether songs are missing: "nothing" would be a guess.
  if (missing.length === 0) await full?.catch((e: unknown) => { if (!(e instanceof Refused && e.gone)) throw e; });
  if (missing.length === 0) notices.say("There is nothing to download.");
  else await download(missing);
}

/** Take songs out of a queue or playlist, with an undo. */
function takeOut(s: Extract<Subject, { kind: "songs" }>): void {
  const p = s.place;
  if (p.in === "playlist") notices.attempt(remove(p.playlist.id, [...p.entries]));
  if (p.in === "queue") player.remove(p.entries);
}

function moveTo(s: Extract<Subject, { kind: "songs" }>, before: "up" | "down"): void {
  const p = s.place;
  if (p.in === "playlist") {
    const to = p[before];
    if (to !== undefined) notices.attempt(move(p.playlist.id, p.entries, to));
  }
  if (p.in === "queue") {
    const to = p[before];
    if (to !== undefined) void player.arrange(p.entries, to, before === "down");
  }
}

/** Play them: where they are when the list knows how, else as they are. */
async function playAll(s: Subject, how: "play" | "shuffle" | "playNext" | "enqueue"): Promise<void> {
  if (how === "play" && s.kind === "songs" && s.start !== undefined) {
    s.start();
    return;
  }
  const starts = how === "play" || how === "shuffle";
  const still = starts ? begun() : undefined;
  const ids = (await tracksOf(s)).map((t) => t.id);
  if (still?.() === false) return;
  if (ids.length === 0) {
    notices.say("Nothing here can be played yet.");
    return;
  }
  if (how === "play") player.play(sourceOf(s), ids, player.shuffled ? undefined : 0);
  else if (how === "shuffle") player.shuffle(sourceOf(s), ids);
  else if (how === "playNext") player.playNext(ids);
  else player.enqueue(ids);
}

async function playRadio(s: Subject): Promise<void> {
  const item = s.kind === "album" ? s.album.id : s.kind === "artist" ? s.artist.id : s.kind === "songs" ? s.tracks[0]?.id : s.kind === "playlist" ? s.playlist.id : undefined;
  if (item !== undefined) await playRadioAround(item);
}

/** A radio around a song, album, artist, playlist or genre, or without one of new music: the server keeps it going. */
export async function playRadioAround(item?: string): Promise<void> {
  await begin(startRadio(item));
}

/** A radio among artists who belong together, an area of the map. */
export async function playRadioAmong(artists: Schemas["ArtistUid"][]): Promise<void> {
  await begin(startRadioAmong(artists));
}

async function begin(plan: Promise<Schemas["RadioPlan"]>): Promise<void> {
  const still = begun();
  let first: Schemas["RadioPlan"];
  try {
    first = await plan;
  } catch (e) {
    if (!(e instanceof Refused && e.gone)) throw e;
    notices.say("No radio: no other music like it was found.");
    return;
  }
  const { of, tracks } = first;
  if (!still()) return;
  player.radio(tracks);
  notices.say(`Radio: ${of.name}`);
}

/** Do it. `e` is the click that chose it: a menu that leads to another opens where the first was. */
export function run(action: Action, s: Subject, e: MouseEvent, of: Target | undefined): void {
  const songs = s.kind === "songs" ? s : undefined;
  const one = songs?.tracks.length === 1 ? songs.tracks[0] : undefined;
  const list = s.kind === "playlist" ? s.playlist : undefined;
  const go = (to: Route | undefined): void => { if (to !== undefined) router.go(to); };
  const attempt = notices.attempt;
  switch (action) {
    case "play":
    case "shuffle":
    case "playNext":
    case "enqueue":
      attempt(playAll(s, action), "Getting the songs…");
      return;
    case "mix":
      attempt(playRadio(s), "Looking for songs near it…");
      return;
    case "addToPlaylist":
      attempt(tracksOf(s).then((t) => { adding.tracks = t; }));
      return;
    case "love":
      if (songs !== undefined && of === undefined) loveAll(songs.tracks);
      else if (of !== undefined) marks.love(of, !marks.loved(of));
      return;
    case "hate":
      if (of?.kind === "recording") hate(of);
      return;
    case "refuse": {
      const [who] = whoOf(s);
      if (who !== undefined) turnedAway({ kind: "artist", id: who.id }, who.name)();
      return;
    }
    // The stars in the menu do it.
    case "rate":
      return;
    case "hide":
      if (of !== undefined) turnedAway(of, subjectName(s))();
      return;
    case "keepHere":
    case "dropHere":
      if (songs !== undefined) attempt(keep(songs.tracks, action === "keepHere"));
      else {
        const pin = pinOf(s, of);
        if (pin === undefined) return;
        notices.say(action === "keepHere" ? "Downloading to this device" : "Removed from this device");
        attempt(offline.keep(...pin, action === "keepHere"));
      }
      return;
    case "download":
      attempt(own(s), "Asking the server to download…");
      return;
    case "give":
      attempt(tracksOf(s).then((tracks) => { giving.choose(e, tracks, s.kind === "album" ? { kind: "release", id: s.album.id } : undefined); }));
      return;
    case "downloadAll":
      if (s.kind === "artist") attempt(downloadCatalogue(`chorus:${s.artist.id}`, s.artist.name, () => artistTracks(s.artist.id)));
      return;
    case "want":
      if (s.kind === "album") attempt(want(`chorus:${s.album.id}`), "Looking at its songs…");
      return;
    case "wantNew":
      if (s.kind === "artist") attempt(follow(`chorus:${s.artist.id}`, s.artist.name));
      return;
    case "coming":
      go({ page: "downloads" });
      return;
    case "removeFromPlaylist":
    case "removeFromQueue":
      if (songs !== undefined) takeOut(songs);
      return;
    case "moveUp":
    case "moveDown":
      if (songs !== undefined) moveTo(songs, action === "moveUp" ? "up" : "down");
      return;
    case "moveIntoQueue":
      if (songs?.place.in === "queue") player.intoQueue(songs.place.entries);
      return;
    case "deleteListen":
      if (songs?.place.in === "listen") attempt(deleteListen(songs.place.listen, songs.place.gone));
      if (s.kind === "listen") attempt(deleteListen(s.listen, s.gone));
      return;
    case "identify":
      router.go({ page: "links" });
      return;
    case "goSong":
      go(one === undefined ? undefined : { page: "song", id: one.recording });
      return;
    case "goAlbum":
      go(one === undefined ? undefined : { page: "album", id: one.album_id });
      return;
    case "goArtist": {
      const by = one?.artist_id ?? (s.kind === "album" ? s.album.artist_id : undefined);
      go(by === null || by === undefined ? undefined : { page: "artist", id: by });
      return;
    }
    case "select":
      songs?.pick?.();
      return;
    case "copySongs":
      if (songs !== undefined) clip.copy(songs.tracks);
      return;
    case "pasteSongs":
      if (list !== undefined) attempt(add(list, clip.tracks));
      return;
    case "saveFile": {
      const one = songs?.tracks[0];
      if (one !== undefined) attempt(saveFile(one), "Asking the server for the file…");
      return;
    }
    case "saveFiles":
      attempt(saveFiles(s), "Asking the server for the files…");
      return;
    case "copyLink":
      attempt(copyLink(s));
      return;
    case "whichFiles":
      if (of?.kind === "release_group") attempt(chooseCopies(e, { level: "album", album: of.id }));
      if (s.kind === "artist") attempt(chooseCopies(e, { level: "artist", artist: s.artist.id }));
      return;
    case "editTags":
      attempt(tracksOf(s).then((tracks) => {
        tagging.songs(tracks, of?.kind === "release_group" ? of : undefined);
        router.go({ page: "tidy", tab: "files" });
      }));
      return;
    case "correct":
      if (of !== undefined) router.go({ page: "edit", of });
      return;
    case "rename":
      if (list !== undefined) attempt(askName(list));
      return;
    case "sharePlaylist":
      if (list !== undefined) {
        sharing.open = list.id;
        router.go({ page: "playlist", id: list.id });
      }
      return;
    case "onListenBrainz":
      if (list !== undefined) {
        keeping.open = list.id;
        router.go({ page: "playlist", id: list.id });
      }
      return;
    case "editRules":
      if (list !== undefined) {
        ruling.open = list.id;
        router.go({ page: "playlist", id: list.id });
      }
      return;
    case "pin":
    case "unpin":
      if (list !== undefined) attempt(pin(list.id, action === "pin"));
      return;
    case "putInFolder":
      if (list !== undefined) attempt(chooseFolder(e, list));
      return;
    case "saveCopy":
      if (list !== undefined) attempt(askCopy(list));
      return;
    case "likeAll":
      if (list !== undefined) attempt(askLikeAll(list));
      return;
    case "undoChange":
      if (list !== undefined) attempt(chooseUndo(e, list.id));
      return;
    case "deletePlaylist":
      if (list !== undefined) attempt(askErase(list));
      return;
  }
}

/** A tick beside what is on already. */
function checked(a: Action, s: Subject, of: Target | undefined): boolean | undefined {
  if (a === "love") return s.kind === "songs" && of === undefined ? s.tracks.every((t) => marks.loved({ kind: "recording", id: t.recording })) : of !== undefined && marks.loved(of);
  return undefined;
}

/** "Love" a song, "Love 3 songs": a menu of many says how many. */
function label(a: Action, s: Subject): string {
  const base: string = ACTIONS[a].label;
  if (a === "pasteSongs") return `Paste ${count(clip.tracks.length, "song")}`;
  if (s.kind !== "songs" || s.tracks.length < 2) return base;
  const n = count(s.tracks.length, "song");
  if (a === "play") return `Play ${n}`;
  if (a === "love") return `Love ${n}`;
  if (a === "download") {
    const missing = ownable(s.tracks).length;
    return missing === s.tracks.length ? base : `Download ${count(missing, "missing song")} to the server`;
  }
  if (a === "copySongs") return `Copy ${n}`;
  if (a === "removeFromPlaylist") return `Remove ${n} from this playlist`;
  return base;
}

/** What stands under the words: where a line leads, or what it does. */
function noteOf(a: Action, s: Subject): string | undefined {
  const one = s.kind === "songs" ? s.tracks[0] : undefined;
  if (a === "goAlbum") return one?.album;
  if (a === "goArtist") return one?.artist ?? (s.kind === "album" ? s.album.artist : undefined);
  return specOf(a).note;
}

/** The menu of this thing, from the model. */
export function itemsFor(s: Subject, e: MouseEvent, of: Target | undefined): Item[] {
  const item = (a: Action): Item => {
    if (a === "refuse") return refuseItem(s);
    const several = a === "goArtist" ? artistItem(s) : undefined;
    if (several !== undefined) return several;
    const spec = specOf(a);
    const on = checked(a, s, of);
    const { label: says, note } = a === "hide" ? awayWords(s.kind === "album" ? "this album" : "this song", "it", of !== undefined && marks.away(of)) : { label: label(a, s), note: noteOf(a, s) };
    return {
      label: says,
      ...(spec.icon === undefined ? {} : { icon: spec.icon }),
      ...(note === undefined || note === "" ? {} : { note }),
      ...(on === undefined ? {} : { checked: on }),
      ...(a === "rate" && of !== undefined ? { stars: of } : {}),
      act: () => { run(a, s, e, of); },
    };
  };
  const list = actionsFor(s, can(s, of)).filter((a) => a !== "rate" || of !== undefined);
  const parts = partsOf(list, s.kind).map(({ section, actions, folded }): Item[] => {
    const items = actions.map(item);
    if (section === "quick") return items.map((i) => ({ ...i, quick: true }));
    // The sleep timer is for what plays.
    if (section === "main" && s.kind === "songs" && s.place.in === "playing") items.push(sleepItem(e));
    const line = FOLDED[section];
    if (folded && line !== undefined) return [{ label: line.label, icon: line.icon, checked: items.some((i) => i.checked === true), opens: items, act: () => undefined }];
    return section === "last" ? items.map((i, n) => ({ ...i, split: n === 0 })) : items;
  });
  return parts.flat();
}

/** What is over its menu. */
function aboutOf(s: Subject, note: string | undefined): About {
  const one = s.kind === "songs" && s.tracks.length === 1 ? s.tracks[0] : undefined;
  const by = one?.artist ?? (s.kind === "album" ? s.album.artist : undefined);
  return { name: subjectName(s), under: [by, note].filter((x) => x !== undefined && x !== "").join(" · "), ...(one === undefined ? {} : { cover: one.cover_url ?? null }) };
}

/** Open its menu: the "…" button, a right click, a long press, the menu key. */
/** `note`: what its list says of it, after its name. */
export function openMenu(e: MouseEvent, s: Subject, note?: string): void {
  menuAt(menu.place(e), s, note);
}

/** The same, where the event's place was read before an `await`. */
export function menuAt(at: Place, s: Subject, note?: string): void {
  // An album's marks are on its release group, which may have to be asked for first.
  notices.attempt(target(s).then((of) => { menu.show(at, itemsFor(s, new MouseEvent("click"), of), aboutOf(s, note)); }));
}

/** Do an action from a key, or from a button of its own (the bar over picked rows). */
export function runHere(action: Action, s: Subject, e: Event): void {
  e.preventDefault();
  const at = e instanceof MouseEvent ? menu.place(e) : undefined;
  if (at !== undefined) menu.show(at, []);
  notices.attempt(target(s).then((of) => { run(action, s, new MouseEvent("click"), of); }));
}

