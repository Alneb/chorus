// Every list's order, chosen with one control (SortBy.svelte) and remembered in this browser (owner,
// 2026-12-14, item 12: "every list must be sortable"), by the rules of sortMemory.ts. Sorting a playlist
// is a way of looking at it: its own order is only rewritten by moving songs.
import { chosen, isUsual, withChoice, type Kept, type SortPlace } from "../sortMemory";
import { readStored, writeStored } from "../stored";
import { arranged, type Choice, type Keys } from "../view";

const KEY = "chorus.sorts";

class Sorts {
  #all: Kept = $state.raw(readStored(KEY));

  of(at: SortPlace): Choice {
    return chosen(this.#all, at);
  }

  set(at: SortPlace, c: Choice): void {
    this.#all = withChoice(this.#all, at, c);
    writeStored(KEY, this.#all);
  }

  usual(at: SortPlace): boolean {
    return isUsual(this.#all, at);
  }

  /** These rows in the list's order. */
  arrange<T>(at: SortPlace, rows: readonly T[], keys: (row: T) => Keys): T[] {
    return arranged(rows, keys, this.of(at));
  }
}

export const sorts = new Sorts();
