/** Where each disc of an album begins among its songs, by the row; nothing on an album of one disc.
 *  `shown`: the rows that are drawn. */
export function discHeads<T extends { disc?: number | null | undefined }>(rows: readonly T[], shown: (row: T) => boolean = () => true): ReadonlyMap<number, number> {
  const heads = new Map<number, number>();
  if (new Set(rows.map((r) => r.disc ?? 1)).size < 2) return heads;
  let last: number | undefined;
  for (const [i, row] of rows.entries()) {
    const disc = row.disc ?? 1;
    if (!shown(row) || disc === last) continue;
    heads.set(i, disc);
    last = disc;
  }
  return heads;
}
