// The searches that led somewhere, the last one first. Pure, so `npm test` covers it.
const KEPT = 8;

/** A web address in place of words: the server says what it leads to. */
export const isLink = (words: string): boolean => /^\s*https?:\/\//.test(words);

/** `words` put first in `list`; the same words written another way are there once, and a link says nothing to a reader. */
export function remembered(list: readonly string[], words: string): string[] {
  const now = words.trim();
  if (now === "" || isLink(now)) return [...list];
  return [now, ...list.filter((w) => w.toLowerCase() !== now.toLowerCase())].slice(0, KEPT);
}
