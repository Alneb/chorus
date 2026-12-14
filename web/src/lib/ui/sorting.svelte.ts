// Every list's order, chosen with one control (SortBy.svelte) and remembered per view in this
// browser (owner, 2026-12-14, item 12: "every list must be sortable"). Sorting a playlist is a way of
// looking at it: its own order is only rewritten by moving songs.
//
// The orders and their names are client-core's (view.ts, shared with the terminal and the apps). A view
// client-core has no list kind for yet borrows the nearest one and renames its first order [G-392].
import { readStored, writeStored } from "../stored";
import { arranged, orders, type Choice, type Keys, type ListKind, type Order } from "../view";

export type SortView = "artist" | "album" | "playlist" | "playlists" | "search" | "history" | "loved";

interface Spec {
  list: ListKind;
  /** The name of the view's own order, when it isn't the borrowed list's. */
  own?: string;
  /** Orders whose value these rows don't carry. */
  without?: readonly Order[];
}

export const VIEWS: Record<SortView, Spec> = {
  artist: { list: "artist", without: ["songs"] },
  album: { list: "playlist", own: "the album's order", without: ["added"] },
  playlist: { list: "playlist" },
  playlists: { list: "playlists" },
  search: { list: "search" },
  history: { list: "search", own: "when you played it" },
  loved: { list: "playlist", own: "when you loved it", without: ["added"] },
};

const KEY = "chorus.sorts";

/** A kept choice that is still one of the view's orders. */
function valid(view: SortView, c: unknown): Choice | undefined {
  if (typeof c !== "object" || c === null || !("by" in c) || !("reversed" in c) || typeof c.reversed !== "boolean") return undefined;
  const { list, without = [] } = VIEWS[view];
  const by = orders(list).find((o) => o === c.by && !without.includes(o));
  return by === undefined ? undefined : { by, reversed: c.reversed };
}

/** The view's first order, the way it starts. */
const start = (view: SortView): Choice => ({ by: orders(VIEWS[view].list)[0] ?? "own", reversed: false });

class Sorts {
  #all: Partial<Record<string, unknown>> = $state(readStored(KEY));

  /** The order chosen for this view; its usual one when none was, or when the kept one no longer is one. */
  of(view: SortView): Choice {
    return valid(view, this.#all[view]) ?? start(view);
  }

  set(view: SortView, c: Choice): void {
    this.#all[view] = c;
    writeStored(KEY, this.#all);
  }

  /** Is the view in its usual order (a history shows its days then)? */
  usual(view: SortView): boolean {
    const c = this.of(view);
    const s = start(view);
    return c.by === s.by && c.reversed === s.reversed;
  }

  /** These rows in the view's order. */
  arrange<T>(view: SortView, rows: readonly T[], keys: (row: T) => Keys): T[] {
    return arranged(rows, keys, this.of(view));
  }
}

export const sorts = new Sorts();
