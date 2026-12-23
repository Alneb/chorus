// A list read a page at a time, where what is played or shuffled needs more of it than is on screen.
// Pure of the page that shows it: tested in rows.test.ts.

interface Options<T> {
  read: (offset: number) => Promise<readonly T[]>;
  /** As many as the server gives at once: fewer are the last. */
  size: number;
  show: (items: readonly T[], done: boolean) => void;
}

/** A queue this long is as much as anyone listens to. */
const AHEAD = 500;

export class Rows<T> {
  readonly #of: Options<T>;
  #items: readonly T[] = [];
  #done = false;
  #reading: Promise<void> | undefined;

  constructor(of: Options<T>) {
    this.#of = of;
  }

  /** The next page; whoever asks while it is read waits for the same one. */
  async more(): Promise<void> {
    if (!this.#done) await (this.#reading ??= this.#next().finally(() => (this.#reading = undefined)));
  }

  async #next(): Promise<void> {
    const items = await this.#of.read(this.#items.length);
    this.#items = [...this.#items, ...items];
    this.#done = items.length < this.#of.size;
    this.#of.show(this.#items, this.#done);
  }

  async all(): Promise<readonly T[]> {
    return this.#upTo(Infinity);
  }

  /** Enough of them to play on from row `i`. */
  async from(i: number): Promise<readonly T[]> {
    return this.#upTo(i + AHEAD);
  }

  async #upTo(count: number): Promise<readonly T[]> {
    while (!this.#done && this.#items.length < count) await this.more();
    return this.#items;
  }
}
