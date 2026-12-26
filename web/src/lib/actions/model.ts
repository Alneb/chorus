// What can be done with each kind of thing, and when. Every way in
// (the "…" button, a right click, a long press, the menu key, a selection of many, a key on a focused row)
// asks `actionsFor`, so the menus can't drift apart. Pure: tested with `node --test` (model.test.ts).
// Doing an action is `lib/ui/act.ts`.
import type { Schemas } from "../api/client";
import type { Playlist, Track } from "../data";
import type { IconName } from "../ui/icons";

type EntryId = Schemas["EntryId"];
type PlaylistEntry = Schemas["PlaylistEntryUid"];
export type Listen = Schemas["ListenDto"];

/**
 * Where some songs sit, which adds what can be done there. A move names the entry to go before
 * (`null`: the end); without it, that way is closed.
 */
export type Place =
  | { in: "list" }
  | { in: "playlist"; playlist: Playlist; entries: readonly PlaylistEntry[]; up?: PlaylistEntry; down?: PlaylistEntry | null }
  | { in: "queue"; entries: readonly EntryId[]; /** All among what the user queued, not the rest of the list. */ queued: boolean; /** Goes before this one. */ up?: EntryId; /** Goes after this one. */ down?: EntryId }
  | { in: "listen"; listen: Pick<Listen, "id" | "title">; /** Once it is deleted. */ gone?: () => void }
  | { in: "playing" };

export interface AlbumRef {
  id: Schemas["ReleaseUid"];
  name: string;
  artist: string;
  artist_id?: Schemas["ArtistUid"] | null;
}

export interface ArtistRef {
  id: Schemas["ArtistUid"];
  name: string;
}

export type Subject =
  | {
      kind: "songs";
      tracks: readonly Track[];
      place: Place;
      /** Plays them where they are (an album from this song on); without it, they play alone. */
      start?: () => void;
      /** Begins picking rows of their list, this one first (a finger has no Ctrl key). */
      pick?: () => void;
    }
  /** A listen known by its words only: no song is linked to it yet. */
  | { kind: "listen"; listen: Pick<Listen, "id" | "title" | "key">; gone?: () => void }
  | { kind: "album"; album: AlbumRef }
  | { kind: "artist"; artist: ArtistRef }
  | { kind: "playlist"; playlist: Playlist };

/** What the person may do and the app can do, beside the subject itself. */
export interface Can {
  /** May correct the library (curation). */
  curate: boolean;
  /** Some of the songs could be owned: streamed, not here as a file. Of an album, artist or playlist, whose songs
   *  aren't known yet: the person may ask for them. */
  ownable: boolean;
  /** A guest: no file here is theirs, to save or to choose between. */
  noFiles?: boolean;
  /** Some of them are on their way into the library, and there is nothing more to ask for. */
  coming?: boolean;
  /** A link to the page can be copied (the browser knows its address). */
  link: boolean;
  /** Songs copied before can be pasted. */
  paste?: boolean;
  /** Whether these songs, or this album, artist or playlist, are kept on this device; unset where none can be (a browser). */
  kept?: boolean;
  /** An administrator of a server with several libraries: these songs can go into another one. */
  give?: boolean;
  /** The one song is hated. */
  hated?: boolean;
}

/** The parts of a menu, the same everywhere and as in the Kotlin app (ui/Menus.kt `Group`): the usual ones as icons on
 *  top, then what is done often. What is done seldom waits behind one line each, and what can't be taken back is last. */
type Section = "quick" | "main" | "never" | "more" | "last";
/** The line that opens a part, and from how many actions on it is worth one. */
export const FOLDED: Partial<Record<Section, { label: string; icon: IconName; from: number }>> = {
  more: { label: "More…", icon: "more", from: 3 },
};
interface Spec {
  label: string;
  icon?: IconName;
  section: Section;
  /** What it does, where the words alone don't say it. */
  note?: string;
  /** Asks something first: the label ends with "…". */
  asks?: true;
}

/** Each action once: its words, its icon, its group in the menu. */
export const ACTIONS = {
  playNext: { label: "Play next", icon: "queue", section: "quick" },
  enqueue: { label: "Add to queue", icon: "list", section: "quick" },
  addToPlaylist: { label: "Add to a playlist…", icon: "plus", section: "quick", asks: true },
  love: { label: "Love", icon: "heart", section: "quick" },
  rate: { label: "Rate", icon: "discover", section: "main" },
  play: { label: "Play", icon: "play", section: "main" },
  shuffle: { label: "Shuffle", icon: "shuffle", section: "main" },
  mix: { label: "Start radio", icon: "mix", section: "main" },
  pasteSongs: { label: "Paste songs", icon: "paste", section: "main" },
  moveIntoQueue: { label: "Move into your queue", icon: "queue", section: "main" },
  goSong: { label: "About this song", icon: "songs", section: "main" },
  goAlbum: { label: "Go to the album", icon: "albums", section: "main" },
  goArtist: { label: "Go to the artist", icon: "artists", section: "main" },
  keepHere: { label: "Download to this device", icon: "keep", section: "main" },
  dropHere: { label: "Remove from this device", icon: "keep", section: "main" },
  saveFile: { label: "Save its file to this device", icon: "keep", section: "main" },
  saveFiles: { label: "Save its files (ZIP)", icon: "keep", section: "main" },
  download: { label: "Download to the server", icon: "get", section: "main" },
  coming: { label: "Downloading to the server: see how far", icon: "get", section: "main" },
  want: { label: "Add to Wanted", icon: "wanted", section: "main" },
  wantNew: { label: "Want their new albums", icon: "wanted", section: "main" },
  editRules: { label: "Change its rules…", icon: "settings", section: "main", asks: true },
  rename: { label: "Rename…", icon: "edit", section: "main", asks: true },
  sharePlaylist: { label: "Share…", icon: "artists", section: "main", asks: true },
  identify: { label: "Say which song it is…", icon: "songs", section: "main", asks: true },
  select: { label: "Pick several", icon: "check", section: "more" },
  hide: { label: "Never play this again", icon: "minus", section: "never" },
  refuse: { label: "Never play this artist again", icon: "noArtist", section: "never" },
  // One star hates a song; here it is only taken back.
  hate: { label: "No longer hated", icon: "hate", section: "more" },
  moveUp: { label: "Move up", icon: "up", section: "more" },
  moveDown: { label: "Move down", icon: "down", section: "more" },
  copySongs: { label: "Copy", icon: "copy", section: "more" },
  copyLink: { label: "Copy link", icon: "link", section: "more" },
  whichFiles: { label: "Which files play…", icon: "disc", section: "more", asks: true },
  saveCopy: { label: "Save a copy…", icon: "plus", section: "more", asks: true },
  likeAll: { label: "Love every song…", icon: "heart", section: "more", asks: true },
  pin: { label: "Pin to the top", icon: "pin", section: "main" },
  unpin: { label: "Unpin", icon: "pin", section: "main" },
  putInFolder: { label: "Put in a folder…", icon: "folder", section: "more", asks: true },
  onListenBrainz: { label: "Keep on ListenBrainz…", icon: "link", section: "more", asks: true },
  undoChange: { label: "Undo a change…", icon: "back", section: "more", asks: true },
  downloadAll: { label: "Download all their albums…", icon: "get", section: "more", asks: true },
  give: { label: "Put into another library…", icon: "albums", section: "more", asks: true },
  editTags: { label: "Edit the tags in the files…", icon: "edit", section: "more", asks: true },
  correct: { label: "Correct it…", icon: "settings", section: "more", asks: true },
  removeFromQueue: { label: "Remove from the queue", icon: "minus", section: "last" },
  removeFromPlaylist: { label: "Remove from this playlist", icon: "minus", section: "last" },
  deleteListen: { label: "Delete this listen…", icon: "trash", section: "last", asks: true },
  deletePlaylist: { label: "Delete…", icon: "trash", section: "last", asks: true },
} as const satisfies Record<string, Spec>;

export type Action = keyof typeof ACTIONS;

export const specOf = (a: Action): Spec => ACTIONS[a];

/** The menu's order: by section, then as listed in `ACTIONS`. */
const isAction = (k: string): k is Action => k in ACTIONS;
const ORDER = Object.keys(ACTIONS).filter(isAction);
const SECTIONS: readonly Section[] = ["quick", "main", "never", "more", "last"];
/** A song is loved and an album is played with one press: the first icon of their menus. */
export const sectionOf = (a: Action, of: Subject["kind"]): Section =>
  (a === "love" && of === "songs") || (a === "play" && of !== "songs") ? "quick" : ACTIONS[a].section;
const rank = (a: Action, of: Subject["kind"]): number => SECTIONS.indexOf(sectionOf(a, of)) * 100 + (a === "love" || (a === "play" && of !== "songs") ? -1 : ORDER.indexOf(a));

/** A list anyone may add to or reorder: not a smart one, not one only to look at. */
export const editable = (p: Playlist): boolean => p.kind === "static" && p.access !== "viewer";

function songs(tracks: readonly Track[], place: Place, can: Can, pick: boolean): Action[] {
  const one = tracks.length === 1 ? tracks[0] : undefined;
  const out: Action[] = ["play", "playNext", "enqueue", "addToPlaylist", "love", "copySongs"];
  if (pick) out.push("select");
  if (tracks.length > 1) out.push("shuffle");
  if (place.in === "playlist" && editable(place.playlist)) {
    out.push("removeFromPlaylist");
    if (place.up !== undefined) out.push("moveUp");
    if (place.down !== undefined) out.push("moveDown");
  }
  if (place.in === "queue") {
    out.push("removeFromQueue");
    if (!place.queued) out.push("moveIntoQueue");
    if (place.up !== undefined) out.push("moveUp");
    if (place.down !== undefined) out.push("moveDown");
  }
  if (place.in === "listen") out.push("deleteListen");
  if (can.kept !== undefined) out.push(can.kept ? "dropHere" : "keepHere");
  if (can.ownable) out.push("download");
  else if (can.coming === true) out.push("coming");
  if (can.give === true) out.push("give");
  if (can.curate) out.push("editTags");
  if (one !== undefined) {
    out.push("mix", ...(can.hated === true ? (["hate"] as const) : []), "rate", "hide", "goSong", "goAlbum");
    if (one.artist_id !== null && one.artist_id !== undefined) out.push("refuse", "goArtist");
    if (can.link) out.push("copyLink", ...((one.streamed ?? null) === null ? files(can, "saveFile") : []));
    if (can.curate) out.push("correct");
  }
  return out;
}

/** What is done with files, for whom there are any. */
const files = (can: Can, action: Action): Action[] => (can.noFiles === true ? [] : [action]);

/** Having all of an album, an artist or a playlist: on the server, and on this device. */
const having = (can: Can): Action[] => [...(can.ownable ? ["download" as const] : []), ...(can.give === true ? ["give" as const] : []), ...(can.kept === undefined ? [] : [can.kept ? "dropHere" as const : "keepHere" as const])];

const listen = (): Action[] => ["play", "identify", "deleteListen"];

function album(a: AlbumRef, can: Can): Action[] {
  const out: Action[] = [...having(can), "play", "shuffle", "mix", "playNext", "enqueue", "addToPlaylist", "love", "rate", "hide", ...files(can, "whichFiles"), "want"];
  if (a.artist_id !== null && a.artist_id !== undefined) out.push("goArtist");
  if (can.link) out.push("copyLink", ...files(can, "saveFiles"));
  if (can.curate) out.push("editTags", "correct");
  return out;
}

function artist(can: Can): Action[] {
  const out: Action[] = [...having(can), "play", "shuffle", "mix", "playNext", "enqueue", "addToPlaylist", "love", "refuse", "rate", ...files(can, "whichFiles"), "wantNew"];
  if (can.ownable) out.push("downloadAll");
  if (can.link) out.push("copyLink");
  if (can.curate) out.push("correct");
  return out;
}

function playlist(p: Playlist, can: Can): Action[] {
  const out: Action[] = [...having(can), "play", "shuffle", "mix", "playNext", "enqueue", p.pinned === true ? "unpin" : "pin", "saveCopy", "likeAll"];
  if (p.access === "owner") out.push("rename", "sharePlaylist", "putInFolder", "deletePlaylist");
  // Not what comes from there.
  if (p.access === "owner" && (p.follows ?? null) === null) out.push("onListenBrainz");
  if (p.kind === "smart" && p.access === "owner") out.push("editRules");
  if (editable(p)) {
    out.push("undoChange");
    if (can.paste === true) out.push("pasteSongs");
  }
  if (can.link) out.push("copyLink", ...files(can, "saveFiles"));
  return out;
}

/** Its name over its menu (a phone's menu sheet says what it is about). */
export function subjectName(s: Subject): string {
  switch (s.kind) {
    case "songs":
      return s.tracks.length === 1 ? (s.tracks[0]?.title ?? "") : `${String(s.tracks.length)} songs`;
    case "listen":
      return s.listen.title;
    case "album":
      return s.album.name;
    case "artist":
      return s.artist.name;
    case "playlist":
      return s.playlist.name;
  }
}

/** An artist who can be turned away. A song goes with its main artist, not with a guest on it. */
export interface Who extends ArtistRef {
  main: boolean;
}

/** Whom a menu can turn away: the artist, or everybody on the song. */
export function whoOf(s: Subject): Who[] {
  if (s.kind === "artist") return [{ ...s.artist, main: true }];
  const one = s.kind === "songs" && s.tracks.length === 1 ? s.tracks[0] : undefined;
  if (one === undefined) return [];
  if (one.artists !== undefined && one.artists.length > 0) return one.artists.map((a, i) => ({ ...a, main: i === 0 }));
  return one.artist_id === null || one.artist_id === undefined ? [] : [{ id: one.artist_id, name: one.artist, main: true }];
}

/** The line that turns something away, or takes that back. What it does is said once it is done, with Undo. The same
 *  words as in the Kotlin app (ui/Menus.kt `awayChoice`). `what`: "this song", an artist's name. */
export function awayWords(what: string, by: "it" | "them" | "guest", away: boolean): { label: string; note?: string } {
  if (away) return { label: `Play ${what} again` };
  const label = `Never play ${what} again`;
  return by === "guest" ? { label, note: "Not this one: they are a guest on it" } : { label };
}

/** What can be done with it, in the menu's order. */
export function actionsFor(s: Subject, can: Can): Action[] {
  const all = s.kind === "songs" ? (s.tracks.length === 0 ? [] : songs(s.tracks, s.place, can, s.pick !== undefined))
    : s.kind === "listen" ? listen()
    : s.kind === "album" ? album(s.album, can)
    : s.kind === "artist" ? artist(can)
    : playlist(s.playlist, can);
  return all.toSorted((a, b) => rank(a, s.kind) - rank(b, s.kind));
}

/** The menu in its parts, the empty ones left out; `folded`: behind the line of that part (`FOLDED`). */
export function partsOf(list: readonly Action[], of: Subject["kind"]): { section: Section; actions: Action[]; folded: boolean }[] {
  // One song plays with a press on it.
  const one = list.includes("goSong");
  // An app has a line of its own to have it on this device; there the bare file is wanted seldom.
  const keeps = list.includes("keepHere") || list.includes("dropHere");
  const folds = (a: Action): boolean => (a === "play" && one) || ((a === "saveFile" || a === "saveFiles") && keeps);
  return SECTIONS.flatMap((section) => {
    const actions = list.filter((a) => (folds(a) ? "more" : sectionOf(a, of)) === section);
    const from = FOLDED[section]?.from;
    return actions.length === 0 ? [] : [{ section, actions, folded: from !== undefined && actions.length >= from }];
  });
}

/** The action a key does on focused rows (Delete takes them out of where they are). */
export function keyAction(key: string, s: Subject, can: Can): Action | undefined {
  const wanted: Partial<Record<string, readonly Action[]>> = {
    Enter: ["play"],
    Delete: ["removeFromPlaylist", "removeFromQueue"],
    Backspace: ["removeFromPlaylist", "removeFromQueue"],
  };
  const there = actionsFor(s, can);
  return wanted[key]?.find((a) => there.includes(a));
}
