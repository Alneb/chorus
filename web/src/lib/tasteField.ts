// Where each artist stands on the page of what was learned: along a line from less to more, the often played larger,
// and none on another. Pure, so `npm test` covers it.

export interface Leaning { lean: number; plays: number; }
export interface Spot { x: number; y: number; r: number; }

/** The smallest and the largest circle's half width, and the room between two. */
const [SMALL, LARGE, GAP] = [15, 40, 5];
/** What a lean can be (the server's `TasteArtist.lean`). */
const [LEAST, MOST] = [-3, 2];

/** 0 (much less) to 1 (more); 0.5 is neither. */
export const along = (lean: number): number => 0.5 + 0.5 * (lean < 0 ? lean / -LEAST : lean / MOST);

/** The places of `all`, on a field `long` along the line and `broad` across it. Many lean alike: half of a place is by
    their order, or most would stand in two heaps. `broad` is kept; a field too short for them grows (`long` of the answer). */
export function field(all: readonly Leaning[], long: number, broad: number): { spots: Spot[]; long: number } {
  // A page that doesn't know its size yet.
  if (long < 2 * LARGE || broad < 2 * LARGE) return { spots: [], long };
  const most = Math.max(4, ...all.map((a) => a.plays));
  const size = (a: Leaning): number => SMALL + (LARGE - SMALL) * Math.sqrt(Math.max(0, a.plays - 1) / most);
  const room = all.reduce((n, a) => n + (2 * size(a) + GAP) ** 2, 0) * 1.35;
  const length = Math.max(long, room / broad);
  const order = all.map((_, i) => i).sort((a, b) => (all[a]?.lean ?? 0) - (all[b]?.lean ?? 0));
  const rank = new Map(order.map((i, nth) => [i, (nth + 0.5) / order.length]));
  const spots: Spot[] = all.map((a) => ({ x: 0, y: 0, r: size(a) }));
  const placed: Spot[] = [];
  // The large ones choose first.
  for (const i of [...order].sort((a, b) => (spots[b]?.r ?? 0) - (spots[a]?.r ?? 0))) {
    const [one, a] = [spots[i], all[i]];
    if (one === undefined || a === undefined) continue;
    const wanted = one.r + (length - 2 * one.r) * ((along(a.lean) + (rank.get(i) ?? 0.5)) / 2);
    let best: { x: number; y: number; far: number } | undefined;
    for (let off = 0; off <= length; off += 4) {
      if (best !== undefined && off > best.far) break;
      for (const x of off === 0 ? [wanted] : [wanted - off, wanted + off]) {
        if (x < one.r || x > length - one.r) continue;
        const beside = placed.filter((o) => Math.abs(o.x - x) < o.r + one.r + GAP);
        const free = (y: number): boolean => beside.every((o) => Math.hypot(o.x - x, o.y - y) >= o.r + one.r + GAP);
        for (let up = 0; up <= broad / 2 - one.r; up += 4) {
          const far = off + up * 0.35;
          if (best !== undefined && far >= best.far) break;
          const y = [broad / 2 - up, broad / 2 + up].find(free);
          if (y !== undefined) { best = { x, y, far }; break; }
        }
      }
    }
    one.x = best?.x ?? wanted;
    one.y = best?.y ?? broad / 2;
    placed.push(one);
  }
  return { spots, long: length };
}

/** What letting go of one at `share` of the line asks for: 1 more, -1 less, 0 as the plays say. */
export const asks = (share: number): number => (share > 0.75 ? 1 : share < 0.25 ? -1 : 0);
