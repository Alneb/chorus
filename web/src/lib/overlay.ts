// What the server said of many things, with what was changed here on top of it: a list that was asked for before a
// heart was pressed doesn't know of it, and mustn't take it off the page. Pure, so `npm test` covers it.

type Values<V> = Pick<Map<string, V>, "get" | "set" | "delete" | "keys">;

export class Overlay<V> {
  /** What is shown. */
  readonly #shown: Values<V>;
  /** What the server has, as far as is known. */
  readonly #there = new Map<string, V>();
  /** Changes not answered yet, by thing, the oldest first. */
  readonly #sent = new Map<string, { value: V | undefined }[]>();
  /** Things the server changed for us, and how many lists were asked for by then: those may not know of it. */
  readonly #taken = new Map<string, number>();
  #asked = 0;
  #answered = 0;

  constructor(shown: Values<V>) {
    this.#shown = shown;
  }

  /** A list is asked for now. What it says is given to the answer, whenever it comes. */
  asks(): (all: ReadonlyMap<string, V>) => void {
    const mine = ++this.#asked;
    return (all) => {
      if (mine < this.#answered) return; // a later one was faster
      this.#answered = mine;
      for (const [key, asked] of this.#taken) if (asked < mine) this.#taken.delete(key);
      const keys = new Set([...this.#shown.keys(), ...this.#there.keys(), ...all.keys()]);
      for (const key of keys) {
        if (!this.#taken.has(key)) put(this.#there, key, all.get(key));
        this.#show(key);
      }
    };
  }

  /** It is `value` now, shown at once, while the server is told. Say what came of that. */
  change(key: string, value: V | undefined): { taken: () => void; refused: () => void } {
    const sent = { value };
    this.#sent.set(key, [...(this.#sent.get(key) ?? []), sent]);
    this.#show(key);
    const over = (): void => {
      const left = (this.#sent.get(key) ?? []).filter((s) => s !== sent);
      if (left.length === 0) this.#sent.delete(key);
      else this.#sent.set(key, left);
      this.#show(key);
    };
    return {
      taken: () => {
        put(this.#there, key, value);
        this.#taken.set(key, this.#asked);
        over();
      },
      refused: over,
    };
  }

  #show(key: string): void {
    const last = this.#sent.get(key)?.at(-1);
    put(this.#shown, key, last === undefined ? this.#there.get(key) : last.value);
  }
}

/** Touches only what differs: every heart on screen reads one entry. */
function put<V>(map: Values<V>, key: string, value: V | undefined): void {
  if (value === undefined) map.delete(key);
  else if (map.get(key) !== value) map.set(key, value);
}
