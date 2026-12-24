// What the user thinks of songs, albums and artists: shown at once, taken back if the server refuses.
import { SvelteMap } from "svelte/reactivity";
import { api, type Schemas } from "./api/client";
import { must, mustBeDone, type Answer } from "./data";
import { InTurn } from "./inTurn";
import { notices } from "./notices.svelte";
import { standing } from "./standing.svelte";

/** A song (`recording`), an album with all its editions (`release_group`) or an artist. */
export type Target = Schemas["TargetRef"];
type Song = Extract<Target, { kind: "recording" }>;
type Artist = Extract<Target, { kind: "artist" }>;
type Feeling = Schemas["Feeling"];
type Stars = Schemas["Stars"];
export const STARS: readonly Stars[] = [1, 2, 3, 4, 5];

const keyOf = (t: Target): string => `${t.kind}/${t.id}`;

function put<V>(map: Map<string, V>, key: string, value: V | undefined): void {
  if (value === undefined) map.delete(key);
  else map.set(key, value);
}

/** Make `map` hold just `now`, touching only what differs: every heart on screen reads one entry. */
function become<V>(map: Map<string, V>, now: ReadonlyMap<string, V>): void {
  for (const key of [...map.keys()]) if (!now.has(key)) map.delete(key);
  for (const [key, value] of now) if (map.get(key) !== value) map.set(key, value);
}

/** The kinds of mark, as the sync stream names their changes. */
const MARKS = ["like", "rating", "star", "exclusion"] as const;
export type Mark = (typeof MARKS)[number];

class Marks {
  #feelings = new SvelteMap<string, Feeling>();
  #ratings = new SvelteMap<string, Stars>();
  #starred = new SvelteMap<string, true>();
  #hidden = new SvelteMap<string, true>();
  #refused = new SvelteMap<string, true>();
  readonly #turns = new InTurn();

  /** Read these kinds from the server (all of them at the start). A guest has loves, and what they turned away. */
  async load(which: readonly Mark[] = MARKS): Promise<void> {
    await Promise.all(which.filter((m) => m === "like" || m === "exclusion" || !standing.guest).map((m) => this.#read(m)));
  }

  async #read(mark: Mark): Promise<void> {
    switch (mark) {
      case "like": {
        const likes = must(await api.GET("/api/likes", { params: { query: { limit: 10_000, brief: true } } }));
        become(this.#feelings, new Map(likes.flatMap((l) => (l.recording === null || l.recording === undefined ? [] : [[keyOf({ kind: "recording", id: l.recording }), l.feeling] as const]))));
        break;
      }
      case "rating":
        become(this.#ratings, new Map(must(await api.GET("/api/ratings")).map((r) => [keyOf(r.target), r.stars] as const)));
        break;
      case "star":
        become(this.#starred, new Map(must(await api.GET("/api/stars")).map((x) => [keyOf(x.target), true] as const)));
        break;
      case "exclusion":
        {
          const all = must(await api.GET("/api/exclusions"));
          const kept = (scope: Schemas["ExclusionScope"]): Map<string, true> => new Map(all.filter((x) => x.scope === scope).map((x) => [keyOf(x.target), true] as const));
          become(this.#hidden, kept("shuffle_radio"));
          become(this.#refused, kept("recommendations"));
        }
        break;
    }
  }

  loved = (t: Target): boolean => (t.kind === "recording" ? this.#feelings.get(keyOf(t)) === "love" : this.#starred.has(keyOf(t)));
  hated = (t: Song): boolean => this.#feelings.get(keyOf(t)) === "hate";
  stars = (t: Target): Stars | undefined => this.#ratings.get(keyOf(t));
  /** An artist never to be suggested or picked. */
  refused = (t: Artist): boolean => this.#refused.has(keyOf(t));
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

  /** Hate an artist: never suggested, and out of shuffles, mixes and radios. Picked on purpose they still play. */
  refuse(t: Artist, on: boolean): void {
    const params = { path: { kind: t.kind, id: t.id }, query: { scope: "recommendations" as const } };
    this.#change(this.#refused, t, on ? true : undefined, () =>
      on ? api.PUT("/api/exclusions/{kind}/{id}", { params }) : api.DELETE("/api/exclusions/{kind}/{id}", { params }),
    );
    this.hide(t, on);
  }

  /** Once the server has answered every change of it. */
  told = (t: Target): Promise<void> => this.#turns.over(keyOf(t));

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
      this.#turns.run(key, send)
        .then(mustBeDone)
        .catch((e: unknown) => {
          // Unless it was changed again since.
          if (map.get(key) === value) put(map, key, was);
          throw e;
        }),
    );
  }
}

export const marks = new Marks();
