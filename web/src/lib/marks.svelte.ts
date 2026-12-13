// Loved and rated songs, shown at once and corrected by the server's answer.
import { SvelteMap, SvelteSet } from "svelte/reactivity";
import { api, type Schemas } from "./api/client";
import { must, mustBeDone } from "./data";
import { notices } from "./notices.svelte";

type Recording = Schemas["RecordingUid"];
type Stars = Schemas["Stars"];
export const STARS: readonly Stars[] = [1, 2, 3, 4, 5];

class Marks {
  loved = new SvelteSet<Recording>();
  ratings = new SvelteMap<Recording, Stars>();

  async load(): Promise<void> {
    const likes = must(await api.GET("/api/likes", { params: { query: { limit: 10_000 } } }));
    this.loved.clear();
    for (const l of likes) {
      if (l.feeling === "love" && l.recording !== null && l.recording !== undefined) this.loved.add(l.recording);
    }
    const ratings = must(await api.GET("/api/ratings"));
    this.ratings.clear();
    for (const r of ratings) if (r.target.kind === "recording") this.ratings.set(r.target.id, r.stars);
  }

  /** Give stars, or (without any) take them away. */
  rate(recording: Recording, stars: Stars | undefined): void {
    const was = this.ratings.get(recording);
    this.#keep(recording, stars);
    notices.attempt(
      this.#sendStars(recording, stars).catch((e: unknown) => {
        this.#keep(recording, was);
        throw e;
      }),
    );
  }

  #keep(recording: Recording, stars: Stars | undefined): void {
    if (stars === undefined) this.ratings.delete(recording);
    else this.ratings.set(recording, stars);
  }

  async #sendStars(recording: Recording, stars: Stars | undefined): Promise<void> {
    const params = { path: { kind: "recording", id: recording } } as const;
    mustBeDone(
      stars === undefined
        ? await api.DELETE("/api/ratings/{kind}/{id}", { params })
        : await api.PUT("/api/ratings/{kind}/{id}", { params, body: { stars } }),
    );
  }

  toggle(recording: Recording): void {
    const was = this.loved.has(recording);
    this.#set(recording, !was);
    notices.attempt(
      this.#send(recording, !was).catch((e: unknown) => {
        this.#set(recording, was);
        throw e;
      }),
    );
  }

  #set(recording: Recording, loved: boolean): void {
    if (loved) this.loved.add(recording);
    else this.loved.delete(recording);
  }

  async #send(recording: Recording, loved: boolean): Promise<void> {
    const params = { path: { recording } };
    mustBeDone(
      loved
        ? await api.PUT("/api/likes/{recording}", { params, body: { feeling: "love" } })
        : await api.DELETE("/api/likes/{recording}", { params }),
    );
  }
}

export const marks = new Marks();
