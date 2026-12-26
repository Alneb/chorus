// Making and changing playlists. The server keeps every change, so each can be taken back.
import { api, type Schemas } from "./api/client";
import { changes } from "./changes.svelte";
import { must, mustBeDone, Refused, type Playlist, type Track } from "./data";
import { count, day } from "./format";
import { notices } from "./notices.svelte";
import type { Tidying } from "./playlistFolders";
import { standing } from "./standing.svelte";
import type { Rules } from "./smart";

type Uid = Schemas["PlaylistUid"];
export type EntryId = Schemas["PlaylistEntryUid"];
export type Edit = Schemas["PlaylistEditDto"];

const at = (id: Uid): { path: { id: Uid } } => ({ path: { id } });

/** One's playlists apart from those a service or the server makes: every week another two. */
export function byMaker(lists: readonly Playlist[]): { own: Playlist[]; made: Playlist[] } {
  const isMade = (p: Playlist): boolean => (p.kind === "external" && (p.follows ?? null) === null) || p.kind === "generated";
  // A pinned one stands on top, not behind the line of the made ones.
  const [own, made] = [lists.filter((p) => !isMade(p) || isPinned(p)), lists.filter((p) => isMade(p) && !isPinned(p))];
  return { own, made };
}

/** A list anyone may add to or reorder: not a smart one, not one only to look at. */
export const editable = (p: Playlist): boolean => p.kind === "static" && p.access !== "viewer";

export async function create(name: string, tracks: readonly Track[] = []): Promise<Playlist> {
  const made = must(await api.POST("/api/playlists", { body: { name } }));
  if (tracks.length > 0) await add(made, tracks);
  else changes.saw("playlists");
  return made;
}

/** A smart one: the server fills it with what meets its rules, and keeps it so. */
export async function createSmart(name: string, rules: Rules): Promise<Playlist> {
  const made = must(await api.POST("/api/playlists", { body: { name, rules } }));
  if (made.kind !== "smart") {
    // An app's server from before smart playlists made an ordinary one: taken back.
    await erase(made.id);
    throw new Refused("This server is too old for smart playlists. They need chorus 0.0.13.", 400);
  }
  changes.saw("playlists");
  return made;
}

export async function setRules(id: Uid, rules: Rules): Promise<void> {
  must(await api.PATCH("/api/playlists/{id}", { params: at(id), body: { rules } }));
  changes.saw("playlists");
}

export const preview = async (rules: Rules): Promise<Schemas["SmartPreview"]> => must(await api.POST("/api/playlists/preview", { body: rules }));

/** Which of one's playlists have this song; none from a server that can't say yet. */
export const holding = async (recording: Schemas["RecordingUid"]): Promise<Uid[]> => (await api.GET("/api/library/recordings/{id}/playlists", { params: { path: { id: recording } } })).data ?? [];

export async function rename(id: Uid, name: string): Promise<void> {
  must(await api.PATCH("/api/playlists/{id}", { params: at(id), body: { name } }));
  changes.saw("playlists");
}

export async function copy(id: Uid, name: string): Promise<Playlist> {
  const made = must(await api.POST("/api/playlists/{id}/copy", { params: at(id), body: { name } }));
  changes.saw("playlists");
  return made;
}

/** A read-only playlist here with the songs of a public one at ListenBrainz. */
export async function follow(address: string): Promise<Playlist> {
  const made = must(await api.POST("/api/playlists/follow", { body: { address } }));
  changes.saw("playlists");
  return made;
}

/** Keep a playlist at ListenBrainz too, or say anew who sees it there. */
export async function putOnListenBrainz(id: Uid, open: boolean): Promise<Schemas["OnListenBrainz"]> {
  const on = must(await api.PUT("/api/playlists/{id}/listenbrainz", { params: at(id), body: { public: open } }));
  changes.saw("playlists");
  return on;
}

export async function takeOffListenBrainz(id: Uid, copyToo: boolean): Promise<void> {
  mustBeDone(await api.DELETE("/api/playlists/{id}/listenbrainz", { params: { ...at(id), query: { delete: copyToo } } }));
  changes.saw("playlists");
}

export async function erase(id: Uid): Promise<void> {
  mustBeDone(await api.DELETE("/api/playlists/{id}", { params: at(id) }));
  changes.saw("playlists");
}

/** Add songs: just before an entry, or at the end. */
export async function add(to: Playlist, tracks: readonly Track[], before: EntryId | null = null): Promise<void> {
  const recordings = tracks.map((t) => t.recording);
  must(await api.POST("/api/playlists/{id}/entries", { params: at(to.id), body: { recordings, before, ids: [] } }));
  changes.saw("playlists");
  notices.say(`Added ${count(tracks.length, "song")} to ${to.name}`, { label: "Undo", act: () => undoMine(to.id, "added", tracks.length) });
}

export async function remove(id: Uid, entries: EntryId[]): Promise<void> {
  must(await api.POST("/api/playlists/{id}/entries/remove", { params: at(id), body: { entries } }));
  changes.saw("playlists");
  notices.say(`Removed ${count(entries.length, "song")}`, { label: "Undo", act: () => undoMine(id, "removed", entries.length) });
}

async function put(id: Uid, entries: readonly EntryId[], before: EntryId | null): Promise<void> {
  const [entry, ...others] = entries;
  if (entry === undefined) return;
  must(await api.POST("/api/playlists/{id}/entries/move", { params: at(id), body: { entry, with: others, before } }));
  changes.saw("playlists");
}

/** Put entries just before another one, or at the end, in the order given. */
export async function move(id: Uid, entries: readonly EntryId[], before: EntryId | null): Promise<void> {
  await put(id, entries, before);
  notices.say(`Moved ${count(entries.length, "song")}`, { label: "Undo", act: () => undoMine(id, "moved", entries.length) });
}

/** Make `entries` the list's own order: every entry of it, as one edit. */
export async function arrange(id: Uid, entries: readonly EntryId[]): Promise<void> {
  await put(id, entries, null);
  notices.say("Saved as the playlist’s own order", { label: "Undo", act: () => undoMine(id, "moved", entries.length) });
}

/** The newest edits, each still to be taken back. */
export async function edits(id: Uid): Promise<Edit[]> {
  const page = must(await api.GET("/api/playlists/{id}/history", { params: { ...at(id), query: { all: true } } }));
  return page.items.filter((e) => (e.undone_by ?? null) === null && (e.undoes ?? null) === null);
}

const DID: Record<Edit["op"], string> = { added: "Added", removed: "Removed", moved: "Moved", matched: "Matched", renamed: "Renamed", member: "Shared" };

/** "“Untrue”", "“Untrue” and 2 others"; "3 songs" when no name is known any more. */
function touched(e: Edit): string {
  if (e.song === null || e.song === undefined) return count(e.entries, "song");
  return `“${e.song}”${e.entries > 1 ? ` and ${count(e.entries - 1, "other")}` : ""}`;
}

function did(e: Edit): string {
  if (e.op === "renamed") return `Renamed to ${e.after ?? "something else"}`;
  if (e.op !== "member") return `${DID[e.op]} ${touched(e)}`;
  const who = e.member ?? "somebody";
  if ((e.after ?? null) === null) return `Took ${who} off it`;
  return e.after === "editor" ? `Let ${who} edit it` : `Let ${who} listen to it`;
}

/** "Removed 3 songs, yesterday". */
export function told(e: Edit): string {
  const time = new Date(e.at).toLocaleTimeString("en", { hour: "2-digit", minute: "2-digit", hour12: false });
  return `${did(e)}, ${day(e.at).toLowerCase()} ${time}`;
}

export async function undo(id: Uid, edit: Edit["id"]): Promise<void> {
  must(await api.POST("/api/playlists/{id}/history/{edit}/undo", { params: { path: { id, edit } } }));
  changes.saw("playlists");
}

/** Take back what was just done here: others may have changed a shared list since. */
async function undoMine(id: Uid, op: Edit["op"], entries: number): Promise<void> {
  const mine = (await edits(id)).find((e) => e.by === standing.user && e.op === op && e.entries === entries);
  if (mine === undefined) throw new Refused("There is nothing left to take back.", 404);
  await undo(id, mine.id);
}

export type Role = Schemas["Role"];
export type Folder = Schemas["FolderDto"];

/** Let somebody see or change the list, or (without a role) no longer. */
export async function share(id: Uid, user: string, role: Role | null): Promise<void> {
  must(await api.PUT("/api/playlists/{id}/members", { params: at(id), body: { user, role } }));
  changes.saw("playlists");
}

export async function giveAway(id: Uid, user: string): Promise<void> {
  must(await api.PUT("/api/playlists/{id}/owner", { params: at(id), body: { user } }));
  changes.saw("playlists");
}

const byName = (a: { name: string }, b: { name: string }): number => a.name.localeCompare(b.name, undefined, { numeric: true });

/** The folders directly in `parent` (none: the outermost), by name; W9 comes before W10. */
export const foldersIn = (folders: readonly Folder[], parent: Folder["id"] | null): Folder[] => folders.filter((f) => (f.parent ?? null) === parent).toSorted(byName);

/** The playlists in a folder and in every folder inside it. */
export function listsWithin(folders: readonly Folder[], lists: readonly Playlist[], id: Folder["id"]): Playlist[] {
  return [...lists.filter((p) => p.folder === id), ...foldersIn(folders, id).flatMap((f) => listsWithin(folders, lists, f.id))];
}

/** "Moods / Night": a folder with the ones it is in. */
export function folderPath(folders: readonly Folder[], id: Folder["id"]): string {
  const f = folders.find((x) => x.id === id);
  if (f === undefined) return "";
  return f.parent === null || f.parent === undefined ? f.name : `${folderPath(folders, f.parent)} / ${f.name}`;
}

export const isPinned = (p: Playlist): boolean => p.pinned === true;
export const pinnedFirst = (lists: readonly Playlist[]): Playlist[] => lists.toSorted((a, b) => Number(isPinned(b)) - Number(isPinned(a)));
/** What stands at the top when playlists are in folders: those in none, and the pinned ones wherever they are. */
export const atTop = (folders: readonly Folder[], lists: readonly Playlist[]): Playlist[] => lists.filter((p) => isPinned(p) || !folders.some((f) => f.id === p.folder));

/** To the top of one's own lists, or no longer: nobody else sees it. */
export async function pin(id: Uid, on: boolean): Promise<void> {
  must(await api.PATCH("/api/playlists/{id}", { params: at(id), body: { pinned: on } }));
  changes.saw("playlists");
}

export async function putIn(id: Uid, folder: Folder["id"] | null): Promise<void> {
  must(await api.PATCH("/api/playlists/{id}", { params: at(id), body: { folder } }));
  changes.saw("playlists");
}

export async function newFolder(name: string, parent: Folder["id"] | null = null): Promise<Folder> {
  const made = must(await api.POST("/api/playlist-folders", { body: { name, parent } }));
  changes.saw("playlists");
  return made;
}

export async function renameFolder(id: Folder["id"], name: string): Promise<void> {
  mustBeDone(await api.PATCH("/api/playlist-folders/{id}", { params: { path: { id } }, body: { name } }));
  changes.saw("playlists");
}

export async function eraseFolder(id: Folder["id"]): Promise<void> {
  mustBeDone(await api.DELETE("/api/playlist-folders/{id}", { params: { path: { id } } }));
  changes.saw("playlists");
}

/** Say which song of the library an entry is. */
export async function match(id: Uid, entry: EntryId, recording: Schemas["RecordingUid"]): Promise<void> {
  must(await api.POST("/api/playlists/{id}/entries/match", { params: at(id), body: { entry, recording } }));
  changes.saw("playlists");
  notices.say("Matched", { label: "Undo", act: () => undoMine(id, "matched", 1) });
}

/** Look an entry up at the stream sources; a sure find is kept at once. */
export async function find(id: Uid, entry: EntryId): Promise<Schemas["EntryFound"]> {
  const found = must(await api.POST("/api/playlists/{id}/entries/find", { params: at(id), body: { entry } }));
  if (found.outcome === "found") changes.saw("playlists");
  return found;
}

export type DeletedPlaylist = Schemas["DeletedPlaylistDto"];

/** The deleted ones that can still come back whole (30 days), the last deleted first. */
export const deletedPlaylists = async (): Promise<DeletedPlaylist[]> => must(await api.GET("/api/playlists/deleted"));

export async function unerase(id: Uid): Promise<Playlist> {
  const back = must(await api.POST("/api/playlists/deleted/{id}/restore", { params: at(id) }));
  changes.saw("playlists");
  return back;
}

/** The deleted imports that aren't in the list of what comes back whole: one deletion can leave both. */
export async function lateImports(kept: readonly DeletedPlaylist[]): Promise<Schemas["DeletedImportDto"][]> {
  return (await deletedImports()).filter((d) => !kept.some((k) => k.name === d.name && k.deleted_at === d.deleted_at));
}

export const deletedImports = async (): Promise<Schemas["DeletedImportDto"][]> => must(await api.GET("/api/playlists/deleted-imports"));

export async function restore(source: string): Promise<void> {
  must(await api.POST("/api/playlists/deleted-imports/restore", { body: { source } }));
  changes.saw("playlists");
}

/** The folder at this path, made where it is missing; `all` learns of it. */
async function folderAt(all: Folder[], path: readonly string[]): Promise<Folder["id"] | null> {
  let at: Folder["id"] | null = null;
  for (const name of path) {
    const parent: Folder["id"] | null = at;
    let here: Folder | undefined = all.find((f) => (f.parent ?? null) === parent && f.name === name);
    if (here === undefined) {
      here = must(await api.POST("/api/playlist-folders", { body: { name, parent } }));
      all.push(here);
    }
    at = here.id;
  }
  return at;
}

export async function tidy(folders: readonly Folder[], plan: Tidying<Folder["id"], Uid>): Promise<void> {
  const all = [...folders];
  try {
    for (const { list, to } of plan.moves) {
      must(await api.PATCH("/api/playlists/{id}", { params: { path: { id: list } }, body: { folder: await folderAt(all, to) } }));
    }
    // Only the folders go: a playlist put in one meanwhile moves up.
    for (const id of plan.gone) mustBeDone(await api.DELETE("/api/playlist-folders/{id}", { params: { path: { id } } }));
  } finally {
    changes.saw("playlists");
  }
}
