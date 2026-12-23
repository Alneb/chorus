// A long list read page by page, whose first page is read again when something changes. Pure, so `npm test` covers it.

interface Row { id: string }

/** `first`, as it is now, and after it what `shown` had below: a row that slid over the edge between them is there
 *  once, whichever way it went. */
export function joined<T extends Row>(first: readonly T[], shown: readonly T[]): T[] {
  const end = first.at(-1)?.id;
  const has = new Set(first.map((r) => r.id));
  return [...first, ...shown.slice(shown.findIndex((r) => r.id === end) + 1).filter((r) => !has.has(r.id))];
}
