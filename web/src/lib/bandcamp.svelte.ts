// One's own account at Bandcamp, for its page and for the places that lead there.
import { api, type Schemas } from "./api/client";
import { must, Refused } from "./data";

export type Mine = Schemas["BandcampDto"];

class Bandcamp {
  /** `null`: none is connected; `undefined`: the server hasn't said. */
  mine: Mine | null | undefined = $state.raw();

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
