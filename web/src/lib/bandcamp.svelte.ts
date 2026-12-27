// One's own account at Bandcamp: what was bought there stands in the library, marked as from there.
import { api, type Schemas } from "./api/client";
import { must, Refused } from "./data";

export type Mine = Schemas["BandcampDto"];
export type Purchase = Schemas["PurchaseDto"];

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
