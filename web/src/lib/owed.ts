// What must be read from the server again, until it was. A reading that fails says nothing on the page, and what was
// to be shown would else stay as it was until the next change, which may never come. Pure, so `npm test` covers it.

/** After a reading that failed; twice as long after each more, up to `MOST`. */
const FIRST = 5_000;
const MOST = 300_000;

export class Owed<K extends string> {
  readonly #read: (key: K) => Promise<unknown>;
  /** Being read, or waiting to be read again: whether it was asked for meanwhile. */
  readonly #under = new Map<K, { again: boolean; failed: number; timer?: ReturnType<typeof setTimeout> }>();

  constructor(read: (key: K) => Promise<unknown>) {
    this.#read = read;
  }

  /** Read this: at once, or once the reading that is under way is over, since that may have begun too early to know. */
  ask(key: K): void {
    const now = this.#under.get(key);
    if (now === undefined) {
      this.#under.set(key, { again: false, failed: 0 });
      this.#go(key);
    } else if (now.timer !== undefined) this.#go(key);
    else now.again = true;
  }

  /** The server is back: what failed is read now. */
  retry(): void {
    for (const [key, { timer }] of this.#under) if (timer !== undefined) this.#go(key);
  }

  #go(key: K): void {
    const now = this.#under.get(key);
    if (now === undefined) return;
    clearTimeout(now.timer);
    delete now.timer;
    now.again = false;
    this.#read(key).then(
      () => {
        if (now.again) this.#go(key);
        else this.#under.delete(key);
      },
      () => {
        const wait = Math.min(FIRST * 2 ** now.failed, MOST);
        now.failed++;
        now.timer = setTimeout(() => { this.#go(key); }, wait);
      },
    );
  }
}
