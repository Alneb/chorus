/* eslint-disable svelte/prefer-svelte-reactivity -- the sets and maps are replaced, never changed */
// The rows picked in the list of what plays next. By their entry, not their place: the queue changes
// under them.
import type { EntryId, QueueEntry } from "../player";

export class QueuePicks {
  picked: ReadonlySet<EntryId> = $state.raw(new Set());
  /** The row the arrow keys are at. */
  at: EntryId | undefined = $state();
  /** Picking by taps, begun from a row's menu. */
  picking = $state(false);
  #anchor: EntryId | undefined;
  readonly #entries: () => readonly QueueEntry[];
  readonly chosen: readonly QueueEntry[] = $derived.by(() => this.#entries().filter((e) => this.picked.has(e.id)));

  constructor(entries: () => readonly QueueEntry[]) {
    this.#entries = entries;
  }

  stop = (): void => {
    this.picked = new Set();
    this.picking = false;
  };

  all = (): void => { this.picked = new Set(this.#entries().map((e) => e.id)); };

  /** From this row on every tap picks. */
  begin(id: EntryId): void {
    this.picking = true;
    this.picked = new Set([id]);
    this.#anchor = id;
  }

  pick(id: EntryId, shift: boolean, toggle: boolean): void {
    const entries = this.#entries();
    const [a, b] = [entries.findIndex((e) => e.id === this.#anchor), entries.findIndex((e) => e.id === id)];
    if (shift && a >= 0) {
      this.picked = new Set(entries.slice(Math.min(a, b), Math.max(a, b) + 1).map((e) => e.id));
      this.at = id;
      return;
    }
    const others = toggle ? [...this.picked].filter((e) => e !== id) : [];
    this.picked = new Set(toggle && this.picked.has(id) ? others : [...others, id]);
    this.#anchor = this.at = id;
  }

  /** What a row's menu or handle acts on: all picked rows when it is one of them. */
  held(id: EntryId): ReadonlySet<EntryId> {
    return this.picked.has(id) ? this.picked : new Set([id]);
  }

  /** The row `by` places from the one the arrows are at. */
  beside(by: number): EntryId | undefined {
    const entries = this.#entries();
    const from = entries.findIndex((e) => e.id === this.at && this.picked.has(e.id));
    return entries[from < 0 ? (by > 0 ? 0 : entries.length - 1) : Math.max(0, Math.min(entries.length - 1, from + by))]?.id;
  }
}
