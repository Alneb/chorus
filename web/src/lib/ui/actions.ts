// What can be done with songs, the same in every menu.
import { playlists, type Track } from "../data";
import { count } from "../format";
import { marks, STARS } from "../marks.svelte";
import { notices } from "../notices.svelte";
import { player } from "../player";
import { add, create, editable } from "../playlists";
import { router } from "../router.svelte";
import { ask } from "./ask.svelte";
import { menu, type Item } from "./menu.svelte";

/** Ask for a name and make a playlist, with these songs in it. */
export async function newPlaylist(tracks: readonly Track[] = []): Promise<void> {
  const name = await ask.name({ title: "New playlist", action: "Create", name: "My playlist" });
  if (name === undefined) return;
  const made = await create(name, tracks);
  if (tracks.length === 0) router.go({ page: "playlist", id: made.id });
}

async function choosePlaylist(e: MouseEvent, tracks: readonly Track[]): Promise<void> {
  const lists = (await playlists()).playlists.filter(editable);
  menu.open(e, [
    { label: "New playlist…", icon: "plus", act: () => { notices.attempt(newPlaylist(tracks)); } },
    ...lists.map((p): Item => ({ label: p.name, icon: "list", act: () => { notices.attempt(add(p, tracks)); } })),
  ]);
}

function chooseStars(e: MouseEvent, t: Track): void {
  const given = marks.ratings.get(t.recording);
  menu.open(e, [
    ...STARS.toReversed().map((n): Item => ({ label: count(n, "star"), checked: n === given, act: () => { marks.rate(t.recording, n); } })),
    ...(given === undefined ? [] : [{ label: "No rating", act: () => { marks.rate(t.recording, undefined); } }]),
  ]);
}

/** The menu of some songs; one song also leads to its album and artist. */
export function songMenu(e: MouseEvent, tracks: readonly Track[], more: Item[] = []): void {
  const ids = tracks.map((t) => t.id);
  const only = tracks.length === 1 ? tracks[0] : undefined;
  const artist = only?.artist_id;
  menu.open(e, [
    { label: "Play next", icon: "queue", act: () => { player.playNext(ids); } },
    { label: "Add to queue", icon: "list", act: () => { player.enqueue(ids); } },
    { label: "Add to a playlist…", icon: "plus", act: () => { notices.attempt(choosePlaylist(e, tracks)); } },
    ...(only === undefined
      ? []
      : [{ label: "Rate…", icon: "discover", act: () => { chooseStars(e, only); } } satisfies Item,
        { label: "Go to album", icon: "albums", act: () => { router.go({ page: "album", id: only.album_id }); } } satisfies Item]),
    ...(artist === null || artist === undefined
      ? []
      : [{ label: "Go to artist", icon: "artists", act: () => { router.go({ page: "artist", id: artist }); } } satisfies Item]),
    ...more,
  ]);
}
