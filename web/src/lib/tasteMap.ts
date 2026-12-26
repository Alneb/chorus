// The map of one's music (docs/design/TASTE-MAP.md): what is drawn, how large, and which names fit. Pure: tested in tasteMap.test.ts.
import type { Schemas } from "./api/client";

type Place = Schemas["MapPlace"];

/** What is in view, in the map's own unit. */
export interface View { x: number; y: number; w: number; h: number }
export interface Circle { x: number; y: number; r: number }

const NONE = 0.12;
const ROOM = 2.6;
/** How far an area reaches beyond its artists, and how far apart two may stand and still be joined. */
export const SHORE = 1.5;
const APART = 4.2;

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

/** An area as land: lines between its artists, to be drawn `2 * SHORE` wide with round ends. Neighbours are joined;
    who is far from all others is an island. */
export function land(its: readonly { x: number; y: number }[]): string {
  const n = (v: number): string => v.toFixed(2);
  return its.map((p, i) => {
    const near = its.slice(i + 1).filter((o) => Math.hypot(o.x - p.x, o.y - p.y) <= APART);
    return `M${n(p.x)} ${n(p.y)}h.01${near.map((o) => `M${n(p.x)} ${n(p.y)}L${n(o.x)} ${n(o.y)}`).join("")}`;
  }).join("");
}

/** A name with the places it may stand at, the best first; each is its upper middle. */
export interface Name { name: string; size: number; at: { x: number; y: number }[]; }

/** What an area is called: as near its middle as there is room, over or under one of its artists; an area of an
    artist or two needs no name. */
export function areaNames(places: readonly Place[], areas: readonly Schemas["MapArea"][], dot: number): (Name & { area: number })[] {
  return areas.flatMap((a, area) => {
    const its = places.filter((p) => p.area === area);
    if (its.length < 3) return [];
    // Half of them are on each side: a few far away don't pull the name along.
    const half = (n: number[]): number => n.sort((x, y) => x - y)[n.length >> 1] ?? 0;
    const [x, y] = [half(its.map((p) => p.x)), half(its.map((p) => p.y))];
    const size = 14;
    const far = (p: { x: number; y: number }): number => Math.hypot(p.x - x, p.y - y);
    const at = its.flatMap((p) => [{ x: p.x, y: p.y - p.radius - (size + 4) * dot }, { x: p.x, y: p.y + p.radius + 2 * dot }]).sort((p, q) => far(p) - far(q));
    return [{ name: areaName(a), size, area, at: [{ x, y: y - (size / 2) * dot }, ...at.slice(0, 24)] }];
  });
}

/** An artist's name: under their circle, else over it. */
export const nameOf = (c: Circle & { name: string }, dot: number, size = 12): Name =>
  ({ name: c.name, size, at: [{ x: c.x, y: c.y + c.r + 3 * dot }, { x: c.x, y: c.y - c.r - (size + 5) * dot }] });

interface Box { l: number; r: number; t: number; b: number }
const across = (o: Box, box: Box): boolean => o.l < box.r && box.l < o.r && o.t < box.b && box.t < o.b;
/** Letters of the East are as wide as high. */
const WIDE = /[\u1100-\u11ff\u2e80-\u9fff\uac00-\ud7af\uf900-\ufaff\uff00-\uff60]/gu;

/** Whose names can be read, and where: those before in the list first, none across another nor over one of `circles`
    large enough to be seen. One at the edge is moved in. `dot`: how much of the map a pixel is. */
export function named(all: readonly (Name | undefined)[], circles: readonly Circle[], view: View, dot: number): Map<number, { x: number; y: number }> {
  const seen = circles.filter((c) => c.r > 5 * dot).map((c) => ({ l: c.x - c.r * 0.8, r: c.x + c.r * 0.8, t: c.y - c.r * 0.8, b: c.y + c.r * 0.8 }));
  const taken: Box[] = [];
  const out = new Map<number, { x: number; y: number }>();
  all.forEach((n, i) => {
    if (n === undefined) return;
    const letters = n.name.length + (n.name.match(WIDE)?.length ?? 0) * 0.75;
    const half = (letters * n.size * 0.29 + 4) * dot;
    for (const at of n.at) {
      if (at.x < view.x || at.x > view.x + view.w || at.y < view.y || at.y + n.size * dot > view.y + view.h) continue;
      const x = Math.max(view.x + half, Math.min(view.x + view.w - half, at.x));
      const box = { l: x - half, r: x + half, t: at.y, b: at.y + n.size * 1.25 * dot };
      if (taken.some((o) => across(o, box)) || seen.some((o) => across(o, box))) continue;
      taken.push(box);
      out.set(i, { x, y: at.y });
      return;
    }
  });
  return out;
}

export const areaName = (a: Schemas["MapArea"]): string =>
  a.genre === null || a.genre === undefined ? a.artists.join(" and ") : a.genre.charAt(0).toUpperCase() + a.genre.slice(1);

/** Areas after each other get colours far apart. */
export const hueOf = (area: number): number => Math.round((40 + area * 137.5) % 360);
