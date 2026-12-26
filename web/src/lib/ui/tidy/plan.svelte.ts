// Work on many files that is planned first, then done when the person says so, and can be taken back:
// moving files, writing tags. The server does it; here is what it says of it, page by page.
import { onDestroy } from "svelte";
import { untilOver } from "../../follow";
import type { Schemas } from "../../api/client";

type State = Schemas["ItemState"];

/** The same of moving files and of writing tags (`TagWriteDto`). */
export type Work = Schemas["MoveDto"];

export interface Page<F> {
  work: Work;
  files: F[];
  next: number | null | undefined;
}

interface Calls<F> {
  /** A page of its files, those in this state where that is asked. */
  page: (id: string, state: State | undefined, after: number | undefined) => Promise<Page<F>>;
  apply: (w: Work) => Promise<Work>;
  undo: (w: Work) => Promise<Work>;
  /** The files shown while it is done and after; all of them when left out. */
  after?: State;
}

const LOOK_AGAIN = 1000;

/** Done, and nobody took it back yet. */
export const canUndo = (w: Work): boolean =>
  (w.state === "done" || w.state === "stopped") && w.done > 0 && (w.undoes === null || w.undoes === undefined) && (w.undone_by === null || w.undone_by === undefined);

export class Plan<F> {
  work: Work | undefined = $state.raw();
  files: F[] = $state.raw([]);
  shown: State | undefined = $state();
  looking = $state(false);
  #next: number | null | undefined = $state();
  #gone = false;
  readonly #calls: Calls<F>;

  /** Called while a component starts. */
  constructor(calls: Calls<F>) {
    this.#calls = calls;
    onDestroy(() => { this.#gone = true; });
  }

  get more(): boolean {
    return this.#next !== null && this.#next !== undefined;
  }

  async page(id: string, state?: State, after?: number): Promise<void> {
    const got = await this.#calls.page(id, state, after);
    this.work = got.work;
    this.shown = state;
    this.files = after === undefined ? got.files : [...this.files, ...got.files];
    this.#next = got.next;
  }

  async showMore(): Promise<void> {
    if (this.work !== undefined && this.#next !== null && this.#next !== undefined) await this.page(this.work.id, this.shown, this.#next);
  }

  /** What would be done; nothing is yet. `first`: which of its files to show. */
  async look(make: () => Promise<Work>, first?: (w: Work) => State | undefined): Promise<void> {
    this.looking = true;
    try {
      const w = await make();
      await this.page(w.id, first?.(w));
    } finally {
      this.looking = false;
    }
  }

  /** Until it is over, or the page is left (the server goes on). */
  async #follow(w: Work): Promise<void> {
    this.close();
    this.work = w;
    const look = async (): Promise<boolean> => {
      await this.page(w.id, this.#calls.after);
      return this.work?.state !== "running";
    };
    if (w.state === "running") await untilOver(look, () => this.#gone, LOOK_AGAIN);
    else await look();
  }

  async apply(w: Work): Promise<void> {
    await this.#follow(await this.#calls.apply(w));
  }

  async undo(w: Work): Promise<void> {
    await this.#follow(await this.#calls.undo(w));
  }

  close(): void {
    this.work = undefined;
    this.files = [];
    this.#next = undefined;
  }
}
