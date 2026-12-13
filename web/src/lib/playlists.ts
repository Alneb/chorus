// Making and changing playlists. The server keeps every change, so each can be taken back.
import { api, type Schemas } from "./api/client";
import { changes } from "./changes.svelte";
import { must, mustBeDone, type Playlist, type Track } from "./data";
import { count, day } from "./format";
import { notices } from "./notices.svelte";

type Uid = Schemas["PlaylistUid"];
export type EntryId = Schemas["PlaylistEntryUid"];
export type Edit = Schemas["PlaylistEditDto"];

const at = (id: Uid): { path: { id: Uid } } => ({ path: { id } });

/** A list anyone may add to or reorder: not a smart one, not one only to look at. */
export const editable = (p: Playlist): boolean => p.kind === "static" && p.access !== "viewer";

export async function create(name: string, tracks: readonly Track[] = []): Promise<Playlist> {
  const made = must(await api.POST("/api/playlists", { body: { name } }));
  if (tracks.length > 0) await add(made, tracks);
  else changes.saw("playlists");
  return made;
}

export async function rename(id: Uid, name: string): Promise<void> {
  must(await api.PATCH("/api/playlists/{id}", { params: at(id), body: { name } }));
  changes.saw("playlists");
}

export async function copy(id: Uid, name: string): Promise<Playlist> {
  const made = must(await api.POST("/api/playlists/{id}/copy", { params: at(id), body: { name } }));
  changes.saw("playlists");
  return made;
}

export async function erase(id: Uid): Promise<void> {
  mustBeDone(await api.DELETE("/api/playlists/{id}", { params: at(id) }));
  changes.saw("playlists");
}

export async function add(to: Playlist, tracks: readonly Track[]): Promise<void> {
  const recordings = tracks.map((t) => t.recording);
  must(await api.POST("/api/playlists/{id}/entries", { params: at(to.id), body: { recordings, ids: [] } }));
  changes.saw("playlists");
  notices.say(`Added ${count(tracks.length, "song")} to ${to.name}`, { label: "Undo", act: () => undoLast(to.id) });
}

export async function remove(id: Uid, entries: EntryId[]): Promise<void> {
  must(await api.POST("/api/playlists/{id}/entries/remove", { params: at(id), body: { entries } }));
  changes.saw("playlists");
  notices.say(`Removed ${count(entries.length, "song")}`, { label: "Undo", act: () => undoLast(id) });
}

/** Put `entry` just before another one, or at the end. */
export async function move(id: Uid, entry: EntryId, before: EntryId | null): Promise<void> {
  must(await api.POST("/api/playlists/{id}/entries/move", { params: at(id), body: { entry, before } }));
  changes.saw("playlists");
}

/** The newest edits, each still to be taken back. */
export async function edits(id: Uid): Promise<Edit[]> {
  const page = must(await api.GET("/api/playlists/{id}/history", { params: at(id) }));
  return page.items.filter((e) => (e.undone_by ?? null) === null && (e.undoes ?? null) === null);
}

const DID: Record<Edit["op"], string> = { added: "Added", removed: "Removed", moved: "Moved", matched: "Matched" };

/** "Removed 3 songs, yesterday". */
export function told(e: Edit): string {
  const time = new Date(e.at).toLocaleTimeString("en", { hour: "2-digit", minute: "2-digit", hour12: false });
  return `${DID[e.op]} ${count(e.entries, "song")}, ${day(e.at).toLowerCase()} ${time}`;
}

export async function undo(id: Uid, edit: Edit["id"]): Promise<void> {
  must(await api.POST("/api/playlists/{id}/history/{edit}/undo", { params: { path: { id, edit } } }));
  changes.saw("playlists");
}

async function undoLast(id: Uid): Promise<void> {
  const last = (await edits(id))[0];
  if (last !== undefined) await undo(id, last.id);
}
