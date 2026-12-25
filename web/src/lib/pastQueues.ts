// The queues left by starting something else, to go back to: each goes on with the song it was at.
import { api, type Schemas } from "./api/client";
import { must, track, type Track } from "./data";
import { ago, count } from "./format";
import { notices } from "./notices.svelte";
import { player } from "./player";
import { begun } from "./player/latest";
import type { Item } from "./ui/menu.svelte";

type Past = Schemas["PastQueueDto"];

const WHOLE: Partial<Record<Past["source"]["kind"], string>> = { library: "All songs", liked: "Loved songs", mix: "A radio", search: "A search" };
const name = (q: Past, t: Track | undefined): string => q.name ?? WHOLE[q.source.kind] ?? (t === undefined ? "Songs" : `${t.title} and others`);

async function back(q: Past): Promise<void> {
  const still = begun();
  const songs = must(await api.GET("/api/queue/past/{id}", { params: { path: { id: q.id } } }));
  if (still()) player.play(songs.source, songs.tracks, songs.start);
}

/** The last one first. */
export async function earlier(): Promise<Item[]> {
  const all = must(await api.GET("/api/queue/past"));
  const songs = await Promise.all(all.map((q) => track(q.current).catch(() => undefined)));
  return all.map((q, i) => ({ label: name(q, songs[i]), note: `${count(q.songs, "song")}, ${ago(q.left_at)}`, act: () => { notices.attempt(back(q)); } }));
}
