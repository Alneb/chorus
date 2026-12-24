// What a playlist's menu does that asks something first (lib/actions/model.ts names them).
import { api, type Schemas } from "../api/client";
import { must, playlists, type Playlist } from "../data";
import { count } from "../format";
import { marks } from "../marks.svelte";
import { notices } from "../notices.svelte";
import { copy, edits, erase, folderPath, follow, newFolder, putIn, rename, told, undo, unerase } from "../playlists";
import { router } from "../router.svelte";
import { ask } from "./ask.svelte";
import { menu, type Item } from "./menu.svelte";

type Uid = Schemas["PlaylistUid"];

export async function askName(p: Playlist): Promise<void> {
  const name = await ask.name({ title: "Rename playlist", action: "Rename", name: p.name });
  if (name !== undefined && name !== p.name) await rename(p.id, name);
}

export async function askCopy(p: Playlist): Promise<void> {
  const name = await ask.name({ title: "Save a copy", action: "Save", name: `${p.name} (copy)` });
  if (name !== undefined) router.go({ page: "playlist", id: (await copy(p.id, name)).id });
}

/** Every song of the list becomes a like (the owner, 2026-12-13: their all-time hits "should be likes"). */
export async function askLikeAll(p: Playlist): Promise<void> {
  const text = "Songs not in the library are loved by title and artist, and found when they arrive. The hearts stay in chorus: they aren't sent to ListenBrainz or Last.fm.";
  if (!(await ask.sure({ title: `Love every song of “${p.name}”?`, text, action: "Love them all" }))) return;
  const done = must(await api.POST("/api/playlists/{id}/like-all", { params: { path: { id: p.id } }, body: { forward: false } }));
  await marks.load();
  notices.say([count(done.liked, "song") + " loved", done.kept > 0 ? `${done.kept.toLocaleString()} already were` : "", done.skipped > 0 ? `${done.skipped.toLocaleString()} without a name to go by` : ""].filter((x) => x !== "").join(", "));
}

export async function askErase(p: Playlist): Promise<void> {
  const text = `“${p.name}” and its order go away. For 30 days they can come back, at the end of the Playlists page. The songs stay in your library.`;
  if (!(await ask.sure({ title: "Delete this playlist?", text, action: "Delete" }))) return;
  // Away first: its page would ask for a list that is gone.
  if (router.route.page === "playlist" && router.route.id === p.id) router.go({ page: "playlists" });
  await erase(p.id);
  notices.say(`“${p.name}” is deleted.`, { label: "Undo", act: async () => { await unerase(p.id); } });
}

/** Somebody's public playlist at ListenBrainz becomes one here, which follows it. */
export async function askFollow(): Promise<void> {
  const address = await ask.name({
    title: "Follow a ListenBrainz playlist", what: "Address of the playlist", action: "Follow", name: "",
    text: "Paste the address of a public playlist. It appears among your playlists and is read again twice a day. Only its maker changes its songs.",
  });
  if (address === undefined) return;
  const made = await follow(address);
  router.go({ page: "playlist", id: made.id });
}

export async function chooseUndo(e: MouseEvent, id: Uid): Promise<void> {
  const done = (await edits(id)).slice(0, 10);
  if (done.length === 0) notices.say("Nothing to undo in this playlist.");
  else menu.open(e, done.map((d) => ({ label: told(d), icon: "back", act: () => { notices.attempt(undo(id, d.id)); } })), "Undo which change?");
}

async function intoNew(id: Uid): Promise<void> {
  const name = await ask.name({ title: "New folder", action: "Create", name: "My folder" });
  if (name !== undefined) await putIn(id, (await newFolder(name)).id);
}

export async function chooseFolder(e: MouseEvent, p: Playlist): Promise<void> {
  const { folders } = await playlists();
  const here = p.folder ?? null;
  menu.open(e, [
    { label: "New folder…", icon: "plus", act: () => { notices.attempt(intoNew(p.id)); } },
    { label: "No folder", checked: here === null, act: () => { notices.attempt(putIn(p.id, null)); } },
    ...folders.map((f): Item => ({ label: folderPath(folders, f.id), checked: f.id === here, act: () => { notices.attempt(putIn(p.id, f.id)); } })),
  ], `Put “${p.name}” in`);
}
