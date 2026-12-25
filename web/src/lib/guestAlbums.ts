// A guest's own library: the albums they saved, and the artists of those and of the songs they love.
import { api, type Schemas } from "./api/client";
import { changes } from "./changes.svelte";
import { kept, must, mustBeDone } from "./data";
import { remember, type FoundCard } from "./found";

const saved = kept<"all", Schemas["GuestAlbumDto"][]>("library", async () => must(await api.GET("/api/guest/albums")));
export const guestAlbums = (): Promise<Schemas["GuestAlbumDto"][]> => saved("all");

export function albumCard(a: Schemas["GuestAlbumDto"]): FoundCard {
  const year = a.year === null || a.year === undefined ? [] : [String(a.year)];
  const card: FoundCard = { to: { page: "found", what: "album", at: a.at }, title: a.title, note: [a.artists.join(", "), ...year].join(" · "), cover: a.cover_url };
  remember(card);
  return card;
}

export async function saveForGuest(at: string, on: boolean): Promise<void> {
  if (on) must(await api.POST("/api/guest/albums", { body: { at } }));
  else mustBeDone(await api.DELETE("/api/guest/albums", { params: { query: { at } } }));
  changes.saw("library");
}

/** Each artist once, in the order of their names. A song names several in one line, which is no page of anybody. */
export function artistsOf(albums: readonly Pick<Schemas["GuestAlbumDto"], "artists">[], songs: readonly string[]): string[] {
  const names = new Map<string, string>();
  for (const name of [...albums.flatMap((a) => a.artists), ...songs.filter((s) => !s.includes(", "))]) {
    if (name !== "" && !names.has(name.toLowerCase())) names.set(name.toLowerCase(), name);
  }
  return [...names.values()].sort((a, b) => a.localeCompare(b));
}
