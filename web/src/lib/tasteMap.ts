// The map of one's music (docs/design/TASTE-MAP.md): what is drawn, how large, and which names fit. Pure: tested in tasteMap.test.ts.
import type { Schemas } from "./api/client";

type Place = Schemas["MapPlace"];

/** What is in view, in the map's own unit. */
export interface View { x: number; y: number; w: number; h: number }
export interface Circle { x: number; y: number; r: number }

const NONE = 0.12;
const ROOM = 1.5;

export const playsOf = (p: Place, year?: number): number => p.years.reduce((n, y) => (year === undefined || y.year === year ? n + y.plays : n), 0);

export const yearsOf = (places: readonly Place[]): number[] => [...new Set(places.flatMap((p) => p.years.map((y) => y.year)))].sort((a, b) => a - b);

/** Each place's size in a year. One scale for all of them, that of all years together: so none is ever larger than the
    room it was given, and the years compare. */
export function sizes(places: readonly Place[], year?: number): number[] {
  if (year === undefined) return places.map((p) => p.radius);
  const most = Math.max(1, ...places.map((p) => playsOf(p)));
  return places.map((p) => {
    const n = playsOf(p, year);
    return n === 0 ? NONE : Math.min(p.radius, 0.25 + 1.1 * Math.sqrt(n / most));
  });
}

/** The view that shows everything in a window `wide` times as wide as high. */
export function whole(all: readonly Circle[], wide: number): View {
  if (all.length === 0) return { x: -5, y: -5 / wide, w: 10, h: 10 / wide };
  const [x0, x1] = [Math.min(...all.map((c) => c.x - c.r)) - ROOM, Math.max(...all.map((c) => c.x + c.r)) + ROOM];
  const [y0, y1] = [Math.min(...all.map((c) => c.y - c.r)) - ROOM, Math.max(...all.map((c) => c.y + c.r)) + ROOM];
  const w = Math.max(x1 - x0, (y1 - y0) * wide);
  return { x: (x0 + x1 - w) / 2, y: (y0 + y1 - w / wide) / 2, w, h: w / wide };
}

/** Nearer (`by` over 1) or farther, with the point `at` staying where it is; between a few artists and `most` wide. */
export function zoomed(v: View, by: number, at: { x: number; y: number }, most: number): View {
  const w = Math.min(most, Math.max(6, v.w / by));
  const k = w / v.w;
  return { x: at.x - (at.x - v.x) * k, y: at.y - (at.y - v.y) * k, w, h: v.h * k };
}

/** Who is under a point: the nearest whose circle, or the finger's own width, reaches it. */
export function under(all: readonly Circle[], at: { x: number; y: number }, finger: number): number | undefined {
  let best: number | undefined;
  let least = Infinity;
  all.forEach((c, i) => {
    const away = Math.hypot(c.x - at.x, c.y - at.y);
    if (away <= Math.max(c.r, finger) && away - c.r < least) [best, least] = [i, away - c.r];
  });
  return best;
}

/** What an area is called, in its middle; one of an artist or two needs no name. */
export function areaNames(places: readonly Place[], areas: readonly Schemas["MapArea"][]): (Circle & { name: string; size: number; area: number })[] {
  return areas.flatMap((a, area) => {
    const its = places.filter((p) => p.area === area);
    if (its.length < 3) return [];
    // Half of them are on each side: a few far away don't pull the name along.
    const half = (n: number[]): number => n.sort((x, y) => x - y)[n.length >> 1] ?? 0;
    return [{ x: half(its.map((p) => p.x)), y: half(its.map((p) => p.y)), r: 0, name: areaName(a), size: 16, area }];
  });
}

/** Whose names can be read, and where their middle is: those before in the list first, and none across another. One at
    the edge is moved in, and one with a size of its own goes up or down to where there is room. `dot`: how much of the map a pixel is. */
export function named(all: readonly (Circle & { name: string; size?: number })[], view: View, dot: number): Map<number, { x: number; y: number }> {
  const taken: { l: number; r: number; t: number; b: number }[] = [];
  const out = new Map<number, { x: number; y: number }>();
  all.forEach((c, i) => {
    if (c.x < view.x || c.x > view.x + view.w || c.y < view.y || c.y > view.y + view.h) return;
    const size = c.size ?? 12;
    const half = (c.name.length * size * 0.29 + 3) * dot;
    const x = Math.max(view.x + half, Math.min(view.x + view.w - half, c.x));
    for (const lines of c.size === undefined ? [0] : [0, -1.3, 1.3, -2.6, 2.6]) {
      const y = c.y + c.r + (2 + lines * size) * dot;
      const box = { l: x - half, r: x + half, t: y, b: y + size * 1.25 * dot };
      if (taken.some((o) => o.l < box.r && box.l < o.r && o.t < box.b && box.t < o.b)) continue;
      taken.push(box);
      out.set(i, { x, y });
      return;
    }
  });
  return out;
}

export const areaName = (a: Schemas["MapArea"]): string =>
  a.genre === null || a.genre === undefined ? a.artists.join(" and ") : a.genre.charAt(0).toUpperCase() + a.genre.slice(1);

/** Areas after each other get colours far apart. */
export const hueOf = (area: number): number => Math.round((40 + area * 137.5) % 360);
