// What order each list was left in: the rules, without the browser or Svelte (sorting.svelte.ts keeps
// the answers). One choice per kind of view, except playlists: each remembers its own (owner, 2026-12-15).
import { orders, type Choice, type ListKind, type Order } from "./view.ts";

export type SortView = "artist" | "album" | "playlist" | "playlists" | "search" | "history" | "loved" | "device" | "downloads";

/** A list whose order is remembered: a kind of view, or one playlist. */
export type SortPlace = Exclude<SortView, "playlist"> | { playlist: string };

/** The kept choices, by `slot`; read back from storage, so anything may be in it. */
export type Kept = Partial<Record<string, unknown>>;

interface Spec {
  list: ListKind;
  /** The name of the view's own order, when it isn't the borrowed list's. */
  own?: string;
  /** Orders whose value these rows don't carry. */
  without?: readonly Order[];
}

// The orders and their names are client-core's (view.ts, shared with the terminal and the apps). A view
// client-core has no list kind for yet borrows the nearest one and renames its first order [G-392].
const VIEWS: Record<SortView, Spec> = {
  artist: { list: "artist", without: ["songs"] },
  album: { list: "playlist", own: "the album's order", without: ["added"] },
  playlist: { list: "playlist" },
  playlists: { list: "playlists" },
  search: { list: "search" },
  history: { list: "search", own: "when you played it" },
  loved: { list: "playlist", own: "when you loved it", without: ["added"] },
  device: { list: "search", own: "as it came here" },
  downloads: { list: "search", own: "newest first" },
};

export const spec = (at: SortPlace): Spec => VIEWS[typeof at === "string" ? at : "playlist"];

/** Never `playlist` alone: the choice all playlists shared until 2026-12-15 is left unread. */
const slot = (at: SortPlace): string => (typeof at === "string" ? at : `playlist:${at.playlist}`);

/** The list's first order, the way it starts. */
const start = (at: SortPlace): Choice => ({ by: orders(spec(at).list)[0] ?? "own", reversed: false });

const same = (a: Choice, b: Choice): boolean => a.by === b.by && a.reversed === b.reversed;

/** The order chosen for this list; its usual one when none was, or when the kept one no longer is one. */
export function chosen(kept: Kept, at: SortPlace): Choice {
  const c = kept[slot(at)];
  if (typeof c !== "object" || c === null || !("by" in c) || !("reversed" in c) || typeof c.reversed !== "boolean") return start(at);
  const { list, without = [] } = spec(at);
  const by = orders(list).find((o) => o === c.by && !without.includes(o));
  return by === undefined ? start(at) : { by, reversed: c.reversed };
}

/** `kept` with this list's choice. The usual order is kept as no choice, so playlists don't pile up. */
export function withChoice(kept: Kept, at: SortPlace, c: Choice): Kept {
  const others = Object.entries(kept).filter(([k]) => k !== slot(at));
  return Object.fromEntries(same(c, start(at)) ? others : [...others, [slot(at), c]]);
}

/** Is the list in its usual order (a history shows its days then)? */
export const isUsual = (kept: Kept, at: SortPlace): boolean => same(chosen(kept, at), start(at));
