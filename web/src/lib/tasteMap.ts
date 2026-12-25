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

/** Whose names can be read: those before in the list first, and none across another or outside the view. `dot`: how
    much of the map a pixel is. */
export function named(all: readonly (Circle & { name: string })[], view: View, dot: number, size = 12): Set<number> {
  const taken: { l: number; r: number; t: number; b: number }[] = [];
  const out = new Set<number>();
  all.forEach((c, i) => {
    if (c.x < view.x || c.x > view.x + view.w || c.y < view.y || c.y > view.y + view.h) return;
    const half = (c.name.length * size * 0.29 + 3) * dot;
    const t = c.y + c.r + 2 * dot;
    const box = { l: c.x - half, r: c.x + half, t, b: t + size * 1.25 * dot };
    if (taken.some((o) => o.l < box.r && box.l < o.r && o.t < box.b && box.t < o.b)) return;
    taken.push(box);
    out.add(i);
  });
  return out;
}

export const areaName = (a: Schemas["MapArea"]): string =>
  a.genre === null || a.genre === undefined ? a.artists.join(" and ") : a.genre.charAt(0).toUpperCase() + a.genre.slice(1);

/** Areas after each other get colours far apart. */
export const hueOf = (area: number): number => Math.round((40 + area * 137.5) % 360);
