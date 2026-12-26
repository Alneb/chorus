// What the user thinks of songs, albums and artists: shown at once, taken back if the server refuses.
import { SvelteMap } from "svelte/reactivity";
import { api, type Schemas } from "./api/client";
import { must, mustBeDone, type Answer } from "./data";
import { InTurn } from "./inTurn";
import { notices } from "./notices.svelte";
import { Overlay } from "./overlay";

/** A song (`recording`), an album with all its editions (`release_group`) or an artist. */
export type Target = Schemas["TargetRef"];
type Song = Extract<Target, { kind: "recording" }>;
type Artist = Extract<Target, { kind: "artist" }>;
type Feeling = Schemas["Feeling"];
type Stars = Schemas["Stars"];
export const STARS: readonly Stars[] = [1, 2, 3, 4, 5];

const keyOf = (t: Target): string => `${t.kind}/${t.id}`;

/** The kinds of mark, as the sync stream names their changes. */
export const MARKS = ["like", "rating", "star", "exclusion"] as const;
export type Mark = (typeof MARKS)[number];

class Marks {
  #feelings = new SvelteMap<string, Feeling>();
  #ratings = new SvelteMap<string, Stars>();
  #starred = new SvelteMap<string, true>();
  #hidden = new SvelteMap<string, true>();
  #refused = new SvelteMap<string, true>();
  /** The same maps, written: what the server says, with what was pressed here on top. */
  readonly #of = {
    feelings: new Overlay(this.#feelings),
    ratings: new Overlay(this.#ratings),
    starred: new Overlay(this.#starred),
    hidden: new Overlay(this.#hidden),
    refused: new Overlay(this.#refused),
  };
  readonly #turns = new InTurn();

  /** Read these kinds from the server (all of them at the start). */
  async load(which: readonly Mark[] = MARKS): Promise<void> {
    await Promise.all(which.map((m) => this.#read(m)));
  }

  async #read(mark: Mark): Promise<void> {
    switch (mark) {
      case "like": {
        const tell = this.#of.feelings.asks();
        const likes = must(await api.GET("/api/likes", { params: { query: { limit: 10_000, brief: true } } }));
        tell(new Map(likes.flatMap((l) => (l.recording === null || l.recording === undefined ? [] : [[keyOf({ kind: "recording", id: l.recording }), l.feeling] as const]))));
        break;
      }
      case "rating": {
        const tell = this.#of.ratings.asks();
        tell(new Map(must(await api.GET("/api/ratings")).map((r) => [keyOf(r.target), r.stars] as const)));
        break;
      }
      case "star": {
        const tell = this.#of.starred.asks();
        tell(new Map(must(await api.GET("/api/stars")).map((x) => [keyOf(x.target), true] as const)));
        break;
      }
      case "exclusion":
        {
          const [hidden, refused] = [this.#of.hidden.asks(), this.#of.refused.asks()];
          const all = must(await api.GET("/api/exclusions"));
          const kept = (scope: Schemas["ExclusionScope"]): Map<string, true> => new Map(all.filter((x) => x.scope === scope).map((x) => [keyOf(x.target), true] as const));
          hidden(kept("shuffle_radio"));
          refused(kept("recommendations"));
        }
        break;
    }
  }

  loved = (t: Target): boolean => (t.kind === "recording" ? this.#feelings.get(keyOf(t)) === "love" : this.#starred.has(keyOf(t)));
  hated = (t: Song): boolean => this.#feelings.get(keyOf(t)) === "hate";
  stars = (t: Target): Stars | undefined => this.#ratings.get(keyOf(t));
  /** Never played unless picked. An artist by either half of it: an older app may have set only one. */
  away = (t: Target): boolean => this.#hidden.has(keyOf(t)) || this.#refused.has(keyOf(t));

  /** A song is loved, an album or artist is starred: the same heart. */
  love(t: Target, on: boolean): void {
    if (t.kind === "recording") {
      this.#feel(t, on ? "love" : undefined);
      return;
    }
    const params = { path: { kind: t.kind, id: t.id } };
    this.#change(this.#of.starred, t, on ? true : undefined, () =>
      on ? api.PUT("/api/stars/{kind}/{id}", { params }) : api.DELETE("/api/stars/{kind}/{id}", { params }),
    );
  }

  hate(t: Song, on: boolean): void {
    this.#feel(t, on ? "hate" : undefined);
  }

  /** Give stars, or (without any) take them away. */
  rate(t: Target, stars: Stars | undefined): void {
    const params = { path: { kind: t.kind, id: t.id } };
    this.#change(this.#of.ratings, t, stars, () =>
      stars === undefined
        ? api.DELETE("/api/ratings/{kind}/{id}", { params })
        : api.PUT("/api/ratings/{kind}/{id}", { params, body: { stars } }),
    );
  }

  hide(t: Target, on: boolean): void {
    const params = { path: { kind: t.kind, id: t.id } };
    this.#change(this.#of.hidden, t, on ? true : undefined, () =>
      on ? api.PUT("/api/exclusions/{kind}/{id}", { params }) : api.DELETE("/api/exclusions/{kind}/{id}", { params }),
    );
  }

  /** Turn an artist away: never suggested, and out of shuffles, mixes and radios. Picked on purpose they still play. */
  refuse(t: Artist, on: boolean): void {
    const params = { path: { kind: t.kind, id: t.id }, query: { scope: "recommendations" as const } };
    this.#change(this.#of.refused, t, on ? true : undefined, () =>
      on ? api.PUT("/api/exclusions/{kind}/{id}", { params }) : api.DELETE("/api/exclusions/{kind}/{id}", { params }),
    );
    this.hide(t, on);
  }

  /** Never again unless it is picked, or take that back. */
  turnAway(t: Target, on: boolean): void {
    if (t.kind === "artist") this.refuse(t, on);
    else this.hide(t, on);
  }

  /** Once the server has answered every change of it. */
  told = (t: Target): Promise<void> => this.#turns.over(keyOf(t));

  #feel(t: Song, feeling: Feeling | undefined): void {
    const params = { path: { recording: t.id } };
    this.#change(this.#of.feelings, t, feeling, () =>
      feeling === undefined
        ? api.DELETE("/api/likes/{recording}", { params })
        : api.PUT("/api/likes/{recording}", { params, body: { feeling } }),
    );
  }

  #change<V>(all: Overlay<V>, t: Target, value: V | undefined, send: () => Promise<Answer<unknown>>): void {
    const key = keyOf(t);
    const change = all.change(key, value);
    notices.attempt(
      this.#turns.run(key, send)
        .then(mustBeDone)
        .then(change.taken, (e: unknown) => {
          change.refused();
          throw e;
        }),
    );
  }
}

export const marks = new Marks();
