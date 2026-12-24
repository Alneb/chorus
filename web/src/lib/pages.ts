// A list read a page at a time as its end comes into sight. Pure of the page that shows it: tested in
// pages.test.ts.

interface Options<T> {
  /** The rows from `offset` on, and whether they are the last. */
  read: (offset: number) => Promise<{ items: readonly T[]; last: boolean }>;
  /** The list as it is now. */
  show: (items: readonly T[], done: boolean) => void;
  /** What this device knew of the list's first page, shown until the server's is here. */
  last?: () => Promise<readonly T[] | undefined>;
}

export class Pages<T> {
  readonly #of: Options<T>;
  #items: readonly T[] = [];
  #done = false;
  #near = false;
  /** Counts up when another list is asked for: answers for the one before are dropped. */
  #list = 0;
  #reading: number | undefined;

  constructor(of: Options<T>) {
    this.#of = of;
  }

  /** Another list (its order or its years changed); the old one stays until its first page is here. */
  again(): Promise<void> {
    this.#list++;
    this.#items = [];
    this.#done = false;
    return this.#read(true);
  }

  /** Whether the end is in sight: pages are read until it isn't (a tall window takes several). */
  near(is: boolean): Promise<void> {
    this.#near = is;
    return this.#read(false);
  }

  /** The next page, also when its end isn't in sight or the last try failed. */
  more(): Promise<void> {
    return this.#read(true);
  }

  async #remembered(list: number): Promise<void> {
    const items = await this.#of.last?.().catch(() => undefined);
    if (items !== undefined && list === this.#list && this.#items.length === 0 && !this.#done) this.#of.show(items, false);
  }

  async #read(first: boolean): Promise<void> {
    const list = this.#list;
    // Who is reading this list goes on by itself; waiting for it here would be a loop that never lets go.
    if (this.#reading === list) return;
    this.#reading = list;
    if (this.#items.length === 0) void this.#remembered(list);
    try {
      for (let due = first; !this.#done && (due || this.#near); due = false) {
        const { items, last } = await this.#of.read(this.#items.length);
        if (list !== this.#list) return;
        this.#items = [...this.#items, ...items];
        this.#done = last || items.length === 0;
        this.#of.show(this.#items, this.#done);
        // The new rows are drawn, and the end may have left, before the next page is asked for.
        await new Promise((resolve) => setTimeout(resolve, 50));
        if (list !== this.#list) return;
      }
    } catch (e) {
      if (list === this.#list) throw e;
    } finally {
      if (this.#reading === list) this.#reading = undefined;
    }
  }
}

/** Tells whether the end of a list is near what one sees, until the returned function is called. */
export function watchEnd(end: HTMLElement, near: (is: boolean) => void): () => void {
  const seen = new IntersectionObserver(
    (entries) => { near(entries.at(-1)?.isIntersecting === true); },
    { root: end.closest("[data-view]"), rootMargin: "600px" },
  );
  seen.observe(end);
  return () => { seen.disconnect(); };
}
