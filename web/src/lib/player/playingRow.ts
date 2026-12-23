// Which row of a list is the one that plays, when the song stands there more than once.

/** The rows of the song `now`; of several, those with the same neighbours as what plays, if any have. */
export function playingRows<T>(rows: readonly { readonly id: T }[], now: T | undefined, before: T | undefined, after: T | undefined): ReadonlySet<number> {
  const at = rows.flatMap((r, i) => (r.id === now ? [i] : []));
  if (at.length < 2) return new Set(at);
  const alike = at.map((i) => Number(rows[i - 1]?.id === before) + Number(rows[i + 1]?.id === after));
  const most = Math.max(...alike);
  return new Set(at.filter((_, k) => alike[k] === most));
}
