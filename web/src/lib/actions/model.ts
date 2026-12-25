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
  /** A guest (GUESTS.md): nothing that asks the library, shares with others or downloads. */
  guest?: boolean;
}

/** The parts of a menu, the same everywhere and as in the Kotlin app (ui/Menus.kt `Group`): the usual ones as icons on
 *  top, the rest under a name, what can't be taken back last. */
type Section = "quick" | "play" | "go" | "library" | "more" | "last";
export const SECTION_NAMES: Record<Section, string> = { quick: "", play: "Play", go: "Go to", library: "Library", more: "More", last: "" };
interface Spec {
  label: string;
  icon?: IconName;
  section: Section;
  /** Asks something first: the label ends with "…". */
  asks?: true;
}

/** Each action once: its words, its icon, its group in the menu. */
export const ACTIONS = {
  play: { label: "Play", icon: "play", section: "play" },
  shuffle: { label: "Shuffle", icon: "shuffle", section: "play" },
  mix: { label: "Start radio", icon: "mix", section: "play" },
  playNext: { label: "Play next", icon: "queue", section: "quick" },
  enqueue: { label: "Add to queue", icon: "list", section: "quick" },
  moveIntoQueue: { label: "Move into your queue", icon: "queue", section: "play" },
  moveUp: { label: "Move up", icon: "up", section: "play" },
  moveDown: { label: "Move down", icon: "down", section: "play" },
  removeFromQueue: { label: "Remove from the queue", icon: "minus", section: "last" },
  removeFromPlaylist: { label: "Remove from this playlist", icon: "minus", section: "last" },
  addToPlaylist: { label: "Add to a playlist…", icon: "plus", section: "quick", asks: true },
  love: { label: "Love", icon: "heart", section: "library" },
  hate: { label: "Hate this song", icon: "hate", section: "library" },
  refuse: { label: "No more of this artist", icon: "noArtist", section: "library" },
  rate: { label: "Rate", icon: "discover", section: "library" },
  refuseArtist: { label: "No more of this artist", icon: "noArtist", section: "play" },
  hide: { label: "Keep out of shuffle", icon: "minus", section: "play" },
  keepHere: { label: "Download to this device", icon: "keep", section: "library" },
  dropHere: { label: "Remove from this device", icon: "keep", section: "library" },
  download: { label: "Download to the server", icon: "get", section: "library" },
  downloadAll: { label: "Download all their albums…", icon: "get", section: "library", asks: true },
  want: { label: "Add to Wanted", icon: "wanted", section: "library" },
  wantNew: { label: "Want their new albums", icon: "wanted", section: "library" },
  saveFiles: { label: "Save its files (ZIP)", icon: "get", section: "more" },
  give: { label: "Put into another library…", icon: "albums", section: "library", asks: true },
  coming: { label: "Downloading to the server: see how far", icon: "get", section: "library" },
  goAlbum: { label: "Go to the album", icon: "albums", section: "go" },
  goArtist: { label: "Go to the artist", icon: "artists", section: "go" },
  goSong: { label: "About this song", icon: "songs", section: "go" },
  select: { label: "Pick several", icon: "check", section: "more" },
  copySongs: { label: "Copy", icon: "copy", section: "more" },
  pasteSongs: { label: "Paste songs", icon: "paste", section: "play" },
  copyLink: { label: "Copy link", icon: "link", section: "more" },
  rename: { label: "Rename…", icon: "edit", section: "more", asks: true },
  editRules: { label: "Change its rules…", icon: "settings", section: "more", asks: true },
  sharePlaylist: { label: "Share…", icon: "artists", section: "more", asks: true },
  putInFolder: { label: "Put in a folder…", icon: "folder", section: "more", asks: true },
  onListenBrainz: { label: "Keep on ListenBrainz…", icon: "link", section: "more", asks: true },
  saveCopy: { label: "Save a copy…", icon: "plus", section: "more", asks: true },
  likeAll: { label: "Love every song…", icon: "heart", section: "library", asks: true },
  undoChange: { label: "Undo a change…", icon: "back", section: "more", asks: true },
  whichFiles: { label: "Which files play…", icon: "disc", section: "play", asks: true },
  editTags: { label: "Edit the tags in the files…", icon: "edit", section: "library", asks: true },
  correct: { label: "Correct it…", icon: "settings", section: "library", asks: true },
  identify: { label: "Say which song it is…", icon: "songs", section: "library", asks: true },
  deleteListen: { label: "Delete this listen…", icon: "trash", section: "last", asks: true },
  deletePlaylist: { label: "Delete…", icon: "trash", section: "last", asks: true },
} as const satisfies Record<string, Spec>;

export type Action = keyof typeof ACTIONS;

export const specOf = (a: Action): Spec => ACTIONS[a];

/** The menu's order: by section, then as listed in `ACTIONS`. */
const isAction = (k: string): k is Action => k in ACTIONS;
const ORDER = Object.keys(ACTIONS).filter(isAction);
const SECTIONS: readonly Section[] = ["quick", "play", "go", "library", "more", "last"];
/** A song is loved and an album is played with one press: the first icon of their menus. */
export const sectionOf = (a: Action, of: Subject["kind"]): Section =>
  (a === "love" && of === "songs") || (a === "play" && of !== "songs") ? "quick" : ACTIONS[a].section;
const rank = (a: Action, of: Subject["kind"]): number => SECTIONS.indexOf(sectionOf(a, of)) * 100 + (a === "love" || a === "play" ? -1 : ORDER.indexOf(a));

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
    out.push("mix", "hate", "rate", "hide", "goSong", "goAlbum");
    if (one.artist_id !== null && one.artist_id !== undefined) out.push("refuseArtist");
    if (can.guest === true || (one.artist_id !== null && one.artist_id !== undefined)) out.push("goArtist");
    if (can.link) out.push("copyLink");
    if (can.curate) out.push("correct");
  }
  return out;
}

/** Having all of an album, an artist or a playlist: on the server, and on this device. */
const having = (can: Can): Action[] => [...(can.ownable ? ["download" as const] : []), ...(can.give === true ? ["give" as const] : []), ...(can.kept === undefined ? [] : [can.kept ? "dropHere" as const : "keepHere" as const])];

const listen = (): Action[] => ["play", "identify", "deleteListen"];

function album(a: AlbumRef, can: Can): Action[] {
  const out: Action[] = [...having(can), "play", "shuffle", "mix", "playNext", "enqueue", "addToPlaylist", "love", "rate", "hide", "whichFiles", "want"];
  if (a.artist_id !== null && a.artist_id !== undefined) out.push("goArtist");
  if (can.link) out.push("copyLink", "saveFiles");
  if (can.curate) out.push("editTags", "correct");
  return out;
}

function artist(can: Can): Action[] {
  const out: Action[] = [...having(can), "play", "shuffle", "mix", "playNext", "enqueue", "addToPlaylist", "love", "refuse", "rate", "hide", "whichFiles", "wantNew"];
  if (can.ownable) out.push("downloadAll");
  if (can.link) out.push("copyLink");
  if (can.curate) out.push("correct");
  return out;
}

function playlist(p: Playlist, can: Can): Action[] {
  const out: Action[] = [...having(can), "play", "shuffle", "mix", "playNext", "enqueue", "saveCopy", "likeAll"];
  if (p.access === "owner") out.push("rename", "sharePlaylist", "putInFolder", "deletePlaylist");
  // Not what comes from there.
  if (p.access === "owner" && (p.follows ?? null) === null) out.push("onListenBrainz");
  if (p.kind === "smart" && p.access === "owner") out.push("editRules");
  if (editable(p)) {
    out.push("undoChange");
    if (can.paste === true) out.push("pasteSongs");
  }
  if (can.link) out.push("copyLink", "saveFiles");
  return out;
}

/** What the server refuses a guest, or leads to a page it lacks. Going to the artist is by name. */
const NOT_A_GUESTS: ReadonlySet<Action> = new Set(["want", "wantNew", "refuse", "refuseArtist", "rate", "download", "downloadAll", "saveFiles", "keepHere", "dropHere", "coming", "goSong", "goAlbum", "copyLink", "sharePlaylist", "onListenBrainz", "editRules", "likeAll", "whichFiles", "correct", "editTags", "identify"]);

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

/** What can be done with it, in the menu's order. */
export function actionsFor(s: Subject, can: Can): Action[] {
  const all = s.kind === "songs" ? (s.tracks.length === 0 ? [] : songs(s.tracks, s.place, can, s.pick !== undefined))
    : s.kind === "listen" ? listen()
    : s.kind === "album" ? album(s.album, can)
    : s.kind === "artist" ? artist(can)
    : playlist(s.playlist, can);
  const open = can.guest !== true ? all : all.filter((a) => !NOT_A_GUESTS.has(a) && !(a === "play" && s.kind === "listen"));
  return open.toSorted((a, b) => rank(a, s.kind) - rank(b, s.kind));
}

/** Where a new section starts: the menu names it above these. */
export function startsSection(list: readonly Action[], i: number, of: Subject["kind"]): boolean {
  const here = list[i];
  const before = list[i - 1];
  return here !== undefined && (before === undefined || sectionOf(here, of) !== sectionOf(before, of));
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
