// What can be done with each kind of thing, and when (docs/REFACTOR-ui-interactions.md §3). Every way in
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
  /** Some of the songs could be owned: streamed, not here as a file. */
  ownable: boolean;
  /** Some of them are on their way into the library, and there is nothing more to ask for. */
  coming?: boolean;
  /** A link to the page can be copied (the browser knows its address). */
  link: boolean;
  /** Songs copied before can be pasted. */
  paste?: boolean;
  /** Whether these songs are kept on this device by themselves; unset where none can be (a browser). */
  kept?: boolean;
  /** A guest (GUESTS.md): nothing that asks the library, shares with others or downloads. */
  guest?: boolean;
}

type Section = "play" | "here" | "keep" | "go" | "share" | "manage" | "delete";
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
  mix: { label: "Start a mix", icon: "mix", section: "play" },
  playNext: { label: "Play next", icon: "queue", section: "play" },
  enqueue: { label: "Add to queue", icon: "list", section: "play" },
  moveIntoQueue: { label: "Move into your queue", icon: "queue", section: "here" },
  moveUp: { label: "Move up", icon: "up", section: "here" },
  moveDown: { label: "Move down", icon: "down", section: "here" },
  removeFromQueue: { label: "Remove from the queue", icon: "minus", section: "here" },
  removeFromPlaylist: { label: "Remove from this playlist", icon: "minus", section: "here" },
  addToPlaylist: { label: "Add to a playlist…", icon: "plus", section: "keep", asks: true },
  love: { label: "Love", icon: "heart", section: "keep" },
  hate: { label: "Hate this song", section: "keep" },
  rate: { label: "Rate…", icon: "discover", section: "keep", asks: true },
  hide: { label: "Keep out of shuffle", section: "keep" },
  keepHere: { label: "Keep on this device", icon: "keep", section: "keep" },
  dropHere: { label: "Stop keeping on this device", icon: "keep", section: "keep" },
  download: { label: "Download into the library", icon: "down", section: "keep" },
  coming: { label: "Downloading into the library: see how far", icon: "down", section: "keep" },
  goSong: { label: "About this song", icon: "songs", section: "go" },
  goAlbum: { label: "Go to album", icon: "albums", section: "go" },
  goArtist: { label: "Go to artist", icon: "artists", section: "go" },
  select: { label: "Select", icon: "check", section: "here" },
  copySongs: { label: "Copy", icon: "copy", section: "share" },
  pasteSongs: { label: "Paste songs", icon: "paste", section: "play" },
  copyLink: { label: "Copy link", icon: "link", section: "share" },
  rename: { label: "Rename…", icon: "edit", section: "manage", asks: true },
  editRules: { label: "Change its rules…", icon: "settings", section: "manage", asks: true },
  sharePlaylist: { label: "Share…", icon: "artists", section: "manage", asks: true },
  putInFolder: { label: "Put in a folder…", icon: "folder", section: "manage", asks: true },
  saveCopy: { label: "Save a copy…", icon: "plus", section: "manage", asks: true },
  likeAll: { label: "Like every song…", icon: "heart", section: "manage", asks: true },
  undoChange: { label: "Undo a change…", icon: "back", section: "manage", asks: true },
  whichFiles: { label: "Which files play…", section: "manage", asks: true },
  editTags: { label: "Edit the tags in their files…", icon: "edit", section: "manage", asks: true },
  correct: { label: "Correct it…", icon: "settings", section: "manage", asks: true },
  identify: { label: "Say which song it is…", icon: "songs", section: "manage", asks: true },
  deleteListen: { label: "Delete this listen…", icon: "trash", section: "delete", asks: true },
  deletePlaylist: { label: "Delete…", icon: "trash", section: "delete", asks: true },
} as const satisfies Record<string, Spec>;

export type Action = keyof typeof ACTIONS;

export const specOf = (a: Action): Spec => ACTIONS[a];

/** The menu's order: by section, then as listed in `ACTIONS`. */
const isAction = (k: string): k is Action => k in ACTIONS;
const ORDER = Object.keys(ACTIONS).filter(isAction);
const SECTIONS: readonly Section[] = ["play", "here", "keep", "go", "share", "manage", "delete"];
const rank = (a: Action): number => SECTIONS.indexOf(ACTIONS[a].section) * 100 + ORDER.indexOf(a);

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
  if (can.curate) out.push("editTags");
  if (one !== undefined) {
    out.push("mix", "hate", "rate", "hide", "goSong", "goAlbum");
    if (can.guest === true || (one.artist_id !== null && one.artist_id !== undefined)) out.push("goArtist");
    if (can.link) out.push("copyLink");
    if (can.curate) out.push("correct");
  }
  return out;
}

const listen = (): Action[] => ["play", "identify", "deleteListen"];

function album(a: AlbumRef, can: Can): Action[] {
  const out: Action[] = ["play", "shuffle", "mix", "playNext", "enqueue", "addToPlaylist", "love", "rate", "hide", "whichFiles"];
  if (a.artist_id !== null && a.artist_id !== undefined) out.push("goArtist");
  if (can.link) out.push("copyLink");
  if (can.curate) out.push("correct");
  return out;
}

function artist(can: Can): Action[] {
  const out: Action[] = ["play", "shuffle", "mix", "playNext", "enqueue", "addToPlaylist", "love", "rate", "hide", "whichFiles"];
  if (can.link) out.push("copyLink");
  if (can.curate) out.push("correct");
  return out;
}

function playlist(p: Playlist, can: Can): Action[] {
  const out: Action[] = ["play", "shuffle", "playNext", "enqueue", "saveCopy", "likeAll"];
  if (p.access === "owner") out.push("rename", "sharePlaylist", "putInFolder", "deletePlaylist");
  if (p.kind === "smart" && p.access === "owner") out.push("editRules");
  if (editable(p)) {
    out.push("undoChange");
    if (can.paste === true) out.push("pasteSongs");
  }
  if (can.link) out.push("copyLink");
  return out;
}

/** What the server refuses a guest, or leads to a page it lacks. Going to the artist is by name. */
const NOT_A_GUESTS: ReadonlySet<Action> = new Set(["mix", "rate", "hide", "download", "coming", "goSong", "goAlbum", "copyLink", "sharePlaylist", "editRules", "likeAll", "whichFiles", "correct", "editTags", "identify"]);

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
  return open.toSorted((a, b) => rank(a) - rank(b));
}

/** Where a new section starts: the menu draws a line above these. */
export function startsSection(list: readonly Action[], i: number): boolean {
  const here = list[i];
  const before = list[i - 1];
  return here !== undefined && before !== undefined && ACTIONS[here].section !== ACTIONS[before].section;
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
