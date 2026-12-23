// The searches that led somewhere, the last one first. Pure, so `npm test` covers it.
const KEPT = 8;

/** `words` put first in `list`; the same words written another way are there once. */
export function remembered(list: readonly string[], words: string): string[] {
  const now = words.trim();
  if (now === "") return [...list];
  return [now, ...list.filter((w) => w.toLowerCase() !== now.toLowerCase())].slice(0, KEPT);
}
