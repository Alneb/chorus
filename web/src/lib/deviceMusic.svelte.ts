// The songs on this device, and the albums and artists they are of (the app only): read from the device's own
// copy, so the library's lists can show them without the server.
import { learn, type Album, type Artist, type Order, type Track } from "./data";
import { notices } from "./notices.svelte";
import { offline, offlineSongs } from "./offline.svelte";

/** An album with something of it here, and how many of its songs that is. */
export type AlbumHere = Pick<Album, "id" | "name" | "artist" | "artist_id" | "cover_url" | "year"> & { songs: number };

class DeviceMusic {
  #known: ReadonlyMap<string, Track> = $state.raw(new Map());
  readonly songs: readonly Track[] = $derived((offline.view?.here ?? []).flatMap((id) => this.#known.get(id) ?? []));
  readonly albums: readonly AlbumHere[] = $derived.by(() => {
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- made anew each time
    const all = new Map<string, AlbumHere>();
    for (const t of this.songs) {
      const a = all.get(t.album_id);
      if (a === undefined) all.set(t.album_id, { id: t.album_id, name: t.album, artist: t.artist, artist_id: t.artist_id ?? null, cover_url: t.cover_url ?? null, year: t.year ?? null, songs: 1 });
      else a.songs += 1;
    }
    return [...all.values()];
  });
  readonly artists: readonly Artist[] = $derived.by(() => {
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- made anew each time
    const all = new Map<string, { artist: Artist; albums: Set<string> }>();
    for (const t of this.songs) {
      if (t.artist_id === null || t.artist_id === undefined) continue;
      const a = all.get(t.artist_id) ?? { artist: { id: t.artist_id, name: t.artist, album_count: 0 }, albums: new Set<string>() };
      a.albums.add(t.album_id);
      a.artist.album_count = a.albums.size;
      all.set(t.artist_id, a);
    }
    return [...all.values()].map((a) => a.artist).toSorted((a, b) => a.name.localeCompare(b.name));
  });
  /** Not reactive: what was asked for already. */
  readonly #asked = new Set<string>();

  /** Call once inside a component that shows them: reads the songs that came since. */
  follow(): void {
    $effect(() => {
      const fresh = (offline.view?.here ?? []).filter((id) => !this.#asked.has(id));
      if (fresh.length === 0) return;
      for (const id of fresh) this.#asked.add(id);
      notices.attempt(
        offlineSongs(fresh).then(
          (songs) => {
            learn(songs);
            this.#known = new Map([...this.#known, ...songs.map((t) => [t.id, t] as const)]);
          },
          (e: unknown) => {
            for (const id of fresh) this.#asked.delete(id);
            throw e;
          },
        ),
      );
    });
  }
}

export const deviceMusic = new DeviceMusic();

interface Sortable { name: string; artist: string; year?: number | null | undefined; length: number }
/** The orders a device knows by itself; the others fall back to the name. */
export function byOrder<T>(rows: readonly T[], order: Order, of: (row: T) => Sortable): T[] {
  const name = (a: Sortable, b: Sortable): number => a.name.localeCompare(b.name);
  const ways: Partial<Record<Order, (a: Sortable, b: Sortable) => number>> = {
    artist: (a, b) => a.artist.localeCompare(b.artist) || name(a, b),
    year: (a, b) => (b.year ?? 0) - (a.year ?? 0) || name(a, b),
    length: (a, b) => a.length - b.length || name(a, b),
  };
  const way = ways[order] ?? name;
  return rows.toSorted((a, b) => way(of(a), of(b)));
}
