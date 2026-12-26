// One question asked once, its answer kept until it is dropped. Pure, so `npm test` covers it.
import { idsIn, stale, type Changed } from "./staleness.ts";

interface Held<T> {
  answer: Promise<T>;
  /** The ids it shows; unknown while it is being asked. */
  shows?: ReadonlySet<string>;
}

interface Ways<T> {
  /** The answer lists what exists, so new rows make it stale (see `stale`). */
  listing?: boolean;
  /** An answer that wasn't whole yet: whoever asks again asks anew. */
  partly?: (value: T) => boolean;
  /** Told of each answer that is still the newest one. */
  told?: (key: string, value: T) => void;
}

export class Kept<K extends string, T> {
  readonly #load: (key: K) => Promise<T>;
  readonly #ways: Ways<T>;
  readonly #held = new Map<K, Held<T>>();

  constructor(load: (key: K) => Promise<T>, ways: Ways<T> = {}) {
    this.#load = load;
    this.#ways = ways;
  }

  /** The answer kept, or else asked for; a failed one is asked for again next time. */
  ask(key: K): Promise<T> {
    const before = this.#held.get(key);
    if (before !== undefined) return before.answer;
    const asked = this.#load(key);
    const h: Held<T> = { answer: asked };
    this.#held.set(key, h);
    // One dropped meanwhile was asked for before something changed: another may be here already, and is newer.
    const isNewest = (): boolean => this.#held.get(key) === h;
    asked.then(
      (value) => {
        if (!isNewest()) return;
        h.shows = idsIn(value);
        this.#ways.told?.(key, value);
        if (this.#ways.partly?.(value) === true) this.#held.delete(key);
      },
      () => {
        if (isNewest()) this.#held.delete(key);
      },
    );
    return asked;
  }

  /** Drop what `changed` made stale. Whether there was any. */
  forget(changed: Changed): boolean {
    let dropped = false;
    for (const [key, h] of this.#held) {
      if (stale(key, h.shows, this.#ways.listing ?? false, changed)) dropped = this.#held.delete(key) || dropped;
    }
    return dropped;
  }
}
