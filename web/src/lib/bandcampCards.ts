// The cards of what was bought and is wished for at Bandcamp.
import type { Schemas } from "./api/client";
import type { FoundCard } from "./found";

/** An album bought twice, as a record and as files, or song by song, is one card. */
function once(cards: readonly FoundCard[]): FoundCard[] {
  const by = new Map<string, FoundCard>();
  for (const c of cards) {
    const to = JSON.stringify(c.to);
    if (!by.has(to)) by.set(to, c);
  }
  return [...by.values()];
}

/** What was bought there and stands in the library, and what is on the wishlist and isn't bought. */
export const boughtCards = (of: readonly Schemas["PurchaseDto"][]): FoundCard[] =>
  once(of.flatMap((p) => (p.album === null || p.album === undefined ? [] : [{ to: { page: "album", id: p.album }, title: p.title, note: p.artist, cover: p.cover_url }])));
export const wishCards = (of: readonly Schemas["WishDto"][], bought: ReadonlyMap<string, unknown>): FoundCard[] =>
  once(of.filter((w) => w.ours === null || w.ours === undefined || !bought.has(w.ours)).map((w) => ({
    to: w.ours !== null && w.ours !== undefined ? { page: "album", id: w.ours } : w.at !== null && w.at !== undefined ? { page: "found", what: "album", at: w.at } : { page: "search", q: w.url },
    title: w.title, note: w.artist, cover: w.cover_url,
  })));
