// Requests about one thing, sent one after the other: a heart tapped twice must reach the server in that
// order, and two requests at once may not.
export class InTurn {
  readonly #last = new Map<string, Promise<unknown>>();

  /** Send it once what was asked about `key` before it is answered, however that went. */
  run<T>(key: string, send: () => Promise<T>): Promise<T> {
    const before = this.#last.get(key);
    const answer = before === undefined ? send() : before.then(send);
    const settled: Promise<void> = answer.then(
      () => { this.#done(key, settled); },
      () => { this.#done(key, settled); },
    );
    this.#last.set(key, settled);
    return answer;
  }

  /** Once everything asked about `key` so far is answered, however that went. */
  async over(key: string): Promise<void> {
    await this.#last.get(key);
  }

  #done(key: string, settled: Promise<unknown>): void {
    if (this.#last.get(key) === settled) this.#last.delete(key);
  }
}
