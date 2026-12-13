// What the user thinks of songs, albums and artists: shown at once, taken back if the server refuses.
import { SvelteMap } from "svelte/reactivity";
import { api, type Schemas } from "./api/client";
import { must, mustBeDone, type Answer } from "./data";
import { notices } from "./notices.svelte";

/** A song (`recording`), an album with all its editions (`release_group`) or an artist. */
export type Target = Schemas["TargetRef"];
type Song = Extract<Target, { kind: "recording" }>;
type Feeling = Schemas["Feeling"];
type Stars = Schemas["Stars"];
export const STARS: readonly Stars[] = [1, 2, 3, 4, 5];

const keyOf = (t: Target): string => `${t.kind}/${t.id}`;

function put<V>(map: Map<string, V>, key: string, value: V | undefined): void {
  if (value === undefined) map.delete(key);
  else map.set(key, value);
}

class Marks {
  #feelings = new SvelteMap<string, Feeling>();
  #ratings = new SvelteMap<string, Stars>();
  #starred = new SvelteMap<string, true>();
  #hidden = new SvelteMap<string, true>();

  async load(): Promise<void> {
    const [likes, ratings, stars, hidden] = await Promise.all([
      api.GET("/api/likes", { params: { query: { limit: 10_000 } } }),
      api.GET("/api/ratings"),
      api.GET("/api/stars"),
      api.GET("/api/exclusions", { params: { query: { scope: "shuffle_radio" } } }),
    ]);
    this.#feelings.clear();
    for (const l of must(likes)) {
      if (l.recording !== null && l.recording !== undefined) this.#feelings.set(keyOf({ kind: "recording", id: l.recording }), l.feeling);
    }
    this.#ratings.clear();
    for (const r of must(ratings)) this.#ratings.set(keyOf(r.target), r.stars);
    this.#starred.clear();
    for (const s of must(stars)) this.#starred.set(keyOf(s.target), true);
    this.#hidden.clear();
    for (const h of must(hidden)) this.#hidden.set(keyOf(h.target), true);
  }

  loved = (t: Target): boolean => (t.kind === "recording" ? this.#feelings.get(keyOf(t)) === "love" : this.#starred.has(keyOf(t)));
  hated = (t: Song): boolean => this.#feelings.get(keyOf(t)) === "hate";
  stars = (t: Target): Stars | undefined => this.#ratings.get(keyOf(t));
  /** Kept out of shuffles. */
  hidden = (t: Target): boolean => this.#hidden.has(keyOf(t));

  /** A song is loved, an album or artist is starred: the same heart. */
  love(t: Target, on: boolean): void {
    if (t.kind === "recording") {
      this.#feel(t, on ? "love" : undefined);
      return;
    }
    const params = { path: { kind: t.kind, id: t.id } };
    this.#change(this.#starred, t, on ? true : undefined, () =>
      on ? api.PUT("/api/stars/{kind}/{id}", { params }) : api.DELETE("/api/stars/{kind}/{id}", { params }),
    );
  }

  hate(t: Song, on: boolean): void {
    this.#feel(t, on ? "hate" : undefined);
  }

  /** Give stars, or (without any) take them away. */
  rate(t: Target, stars: Stars | undefined): void {
    const params = { path: { kind: t.kind, id: t.id } };
    this.#change(this.#ratings, t, stars, () =>
      stars === undefined
        ? api.DELETE("/api/ratings/{kind}/{id}", { params })
        : api.PUT("/api/ratings/{kind}/{id}", { params, body: { stars } }),
    );
  }

  hide(t: Target, on: boolean): void {
    const params = { path: { kind: t.kind, id: t.id } };
    this.#change(this.#hidden, t, on ? true : undefined, () =>
      on ? api.PUT("/api/exclusions/{kind}/{id}", { params }) : api.DELETE("/api/exclusions/{kind}/{id}", { params }),
    );
  }

  #feel(t: Song, feeling: Feeling | undefined): void {
    const params = { path: { recording: t.id } };
    this.#change(this.#feelings, t, feeling, () =>
      feeling === undefined
        ? api.DELETE("/api/likes/{recording}", { params })
        : api.PUT("/api/likes/{recording}", { params, body: { feeling } }),
    );
  }

  #change<V>(map: Map<string, V>, t: Target, value: V | undefined, send: () => Promise<Answer<unknown>>): void {
    const key = keyOf(t);
    const was = map.get(key);
    put(map, key, value);
    notices.attempt(
      send()
        .then(mustBeDone)
        .catch((e: unknown) => {
          put(map, key, was);
          throw e;
        }),
    );
  }
}

export const marks = new Marks();
