// What happened here last, line by line: it goes along with a report of trouble, and nowhere else.
const MOST = 60;
const LONGEST = 300;

let steps: string[] = [];

export function step(what: string, now = new Date()): void {
  const line = `${now.toISOString().slice(11, 19)} ${what.slice(0, LONGEST)}`;
  steps = [...steps, line].slice(-MOST);
}

export function lastSteps(): string {
  return steps.join("\n");
}

/** Which troubles are told by themselves: each once in a while, and only so many while the page is open. */
export class Telling {
  static readonly #AGAIN = 10 * 60_000;
  static readonly #MOST = 20;
  readonly #told = new Map<string, number>();
  #count = 0;

  may(what: string, now = Date.now()): boolean {
    const before = this.#told.get(what);
    if (this.#count >= Telling.#MOST || (before !== undefined && now - before < Telling.#AGAIN)) return false;
    this.#told.set(what, now);
    this.#count += 1;
    return true;
  }
}

/** When a person is asked whether they want to report what failed: seldom, and never twice about one thing, so that it
 *  stays an offer. What isn't offered is told by itself all the same (`Telling`). */
export class Suggesting {
  static readonly #AGAIN = 30 * 60_000;
  static readonly #MOST = 3;
  readonly #about = new Set<string>();
  #last = -Infinity;

  may(what: string, now = Date.now()): boolean {
    if (this.#about.has(what) || this.#about.size >= Suggesting.#MOST || now - this.#last < Suggesting.#AGAIN) return false;
    this.#about.add(what);
    this.#last = now;
    return true;
  }
}

/** A mistake of the program: no answer, a refusal and a question given up are not. */
export function isMistake(e: unknown): e is Error {
  if (!(e instanceof Error)) return false;
  if (e.name !== "TypeError") return e.name === "ReferenceError" || e.name === "RangeError" || e.name.startsWith("Svelte");
  // What browsers call a request without an answer.
  return !/fetch|network|load failed|import/i.test(e.message);
}
