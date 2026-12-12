// What can be done with songs, the same in every menu.
import { api, type Schemas } from "../api/client";
import { forget, must, playlists, type Track } from "../data";
import { count } from "../format";
import { notices } from "../notices.svelte";
import { player } from "../player";
import { router } from "../router.svelte";
import { menu, type Item } from "./menu.svelte";

async function add(to: Schemas["PlaylistDto"], tracks: readonly Track[]): Promise<void> {
  const recordings = tracks.map((t) => t.recording);
  must(
    await api.POST("/api/playlists/{id}/entries", { params: { path: { id: to.id } }, body: { recordings, ids: [] } }),
  );
  forget("playlists");
  notices.say(`Added ${count(tracks.length, "song")} to ${to.name}`);
}

async function choosePlaylist(e: MouseEvent, tracks: readonly Track[]): Promise<void> {
  const lists = (await playlists()).playlists.filter((p) => p.kind === "static" && p.access !== "viewer");
  if (lists.length === 0) {
    notices.say("You have no playlists yet.");
    return;
  }
  menu.open(
    e,
    lists.map((p): Item => ({
      label: p.name,
      icon: "list",
      act: () => {
        notices.attempt(add(p, tracks));
      },
    })),
  );
}

/** The menu of some songs; one song also leads to its album and artist. */
export function songMenu(e: MouseEvent, tracks: readonly Track[], more: Item[] = []): void {
  const ids = tracks.map((t) => t.id);
  const only = tracks.length === 1 ? tracks[0] : undefined;
  const artist = only?.artist_id;
  menu.open(e, [
    { label: "Play next", icon: "queue", act: () => { player.playNext(ids); } },
    { label: "Add to queue", icon: "list", act: () => { player.enqueue(ids); } },
    { label: "Add to a playlist…", icon: "heart", act: () => { notices.attempt(choosePlaylist(e, tracks)); } },
    ...(only === undefined
      ? []
      : [{ label: "Go to album", icon: "albums", act: () => { router.go({ page: "album", id: only.album_id }); } } satisfies Item]),
    ...(artist === null || artist === undefined
      ? []
      : [{ label: "Go to artist", icon: "artists", act: () => { router.go({ page: "artist", id: artist }); } } satisfies Item]),
    ...more,
  ]);
}
