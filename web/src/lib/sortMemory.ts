// What order each list was left in: the rules, without the browser or Svelte (sorting.svelte.ts keeps
// the answers). One choice per kind of view, except playlists: each remembers its own (owner, 2026-12-15).
import { orders, type Choice, type ListKind, type Order } from "./view.ts";

export type SortView = "artist" | "album" | "playlist" | "playlists" | "search" | "history" | "loved" | "device" | "downloads" | "genres" | "composers";

/** A list whose order is remembered: a kind of view, or one playlist. */
export type SortPlace = Exclude<SortView, "playlist"> | { playlist: string };

/** The kept choices, by `slot`; read back from storage, so anything may be in it. */
export type Kept = Partial<Record<string, unknown>>;

/** The view's list: its orders and their names are client-core's (view.ts, shared with the terminal and the apps). */
export const listOf = (at: SortPlace): ListKind => (typeof at !== "string" ? "playlist" : at === "genres" || at === "composers" ? "playlists" : at);

/** Orders whose value the web's rows don't carry. */
const without = (at: SortPlace): readonly Order[] => (at === "artist" ? ["songs"] : at === "genres" || at === "composers" ? ["added", "made", "owner"] : []);

/** The orders this list offers, its usual one first. */
export const ordersOf = (at: SortPlace): readonly Order[] => orders(listOf(at)).filter((o) => !without(at).includes(o));

/** Never `playlist` alone: the choice all playlists shared until 2026-12-15 is left unread. */
const slot = (at: SortPlace): string => (typeof at === "string" ? at : `playlist:${at.playlist}`);

/** The list's first order, the way it starts. */
const start = (at: SortPlace): Choice => ({ by: ordersOf(at)[0] ?? "own", reversed: false });

const same = (a: Choice, b: Choice): boolean => a.by === b.by && a.reversed === b.reversed;

/** The order chosen for this list; its usual one when none was, or when the kept one no longer is one. */
export function chosen(kept: Kept, at: SortPlace): Choice {
  const c = kept[slot(at)];
  if (typeof c !== "object" || c === null || !("by" in c) || !("reversed" in c) || typeof c.reversed !== "boolean") return start(at);
  const by = ordersOf(at).find((o) => o === c.by);
  return by === undefined ? start(at) : { by, reversed: c.reversed };
}

/** `kept` with this list's choice. The usual order is kept as no choice, so playlists don't pile up. */
export function withChoice(kept: Kept, at: SortPlace, c: Choice): Kept {
  const others = Object.entries(kept).filter(([k]) => k !== slot(at));
  return Object.fromEntries(same(c, start(at)) ? others : [...others, [slot(at), c]]);
}

/** Is the list in its usual order (a history shows its days then)? */
export const isUsual = (kept: Kept, at: SortPlace): boolean => same(chosen(kept, at), start(at));
