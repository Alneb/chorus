// One's own account at Bandcamp: what was bought there stands in the library, marked as from there.
import { api, type Schemas } from "./api/client";
import { must, Refused } from "./data";
import type { FoundCard } from "./found";

export type Mine = Schemas["BandcampDto"];
export type Purchase = Schemas["PurchaseDto"];

/** What was bought there and stands in the library, and what is on the wishlist and isn't bought. */
export const boughtCards = (of: readonly Purchase[]): FoundCard[] =>
  of.flatMap((p) => (p.album === null || p.album === undefined ? [] : [{ to: { page: "album", id: p.album }, title: p.title, note: p.artist, cover: p.cover_url }]));
export const wishCards = (of: readonly Schemas["WishDto"][], bought: ReadonlyMap<string, Purchase>): FoundCard[] =>
  of.filter((w) => w.ours === null || w.ours === undefined || !bought.has(w.ours)).map((w) => ({
    to: w.ours !== null && w.ours !== undefined ? { page: "album", id: w.ours } : w.at !== null && w.at !== undefined ? { page: "found", what: "album", at: w.at } : { page: "search", q: w.url },
    title: w.title, note: w.artist, cover: w.cover_url,
  }));
export const lists = async (): Promise<Schemas["BandcampListsDto"]> => must(await api.GET("/api/bandcamp/lists"));

class Bandcamp {
  /** `null`: none is connected; `undefined`: the server hasn't said. */
  mine: Mine | null | undefined = $state.raw();
  /** The purchases by the album they are here. */
  readonly albums: ReadonlyMap<string, Purchase> = $derived(new Map((this.mine?.purchases ?? []).flatMap((p) => (p.album === null || p.album === undefined ? [] : [[p.album, p]]))));

  async load(): Promise<Mine | null> {
    try {
      return (this.mine = must(await api.GET("/api/bandcamp")));
    } catch (e) {
      if (e instanceof Refused && e.status === 404) return (this.mine = null);
      throw e;
    }
  }
}

export const bandcamp = new Bandcamp();
