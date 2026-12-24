// The searches that led somewhere, the last one first. Pure, so `npm test` covers it.
const KEPT = 8;

/** A web address or `spotify:track:…` in place of words: the server says what it leads to. */
export const isLink = (words: string): boolean => /^\s*(https?:\/\/|spotify:\w+:\S)/.test(words);

/** What an address asks to look for: its own words, or what another app shared: the link in that, else all of it. */
export function wanted(query: string): string {
  const at = new URLSearchParams(query);
  const shared = [at.get("url"), at.get("text"), at.get("title")].filter((s) => s !== null && s.trim() !== "").join(" ");
  return at.get("q") ?? /https?:\/\/\S+/.exec(shared)?.[0] ?? shared.trim().replace(/\s+/g, " ");
}

/** `words` put first in `list`; the same words written another way are there once, and a link says nothing to a reader. */
export function remembered(list: readonly string[], words: string): string[] {
  const now = words.trim();
  if (now === "" || isLink(now)) return [...list];
  return [now, ...list.filter((w) => w.toLowerCase() !== now.toLowerCase())].slice(0, KEPT);
}
