// The colour a cover lends to what shows it. The rule of the other apps (client-core's accent.rs),
// written again for the browser and shared with its tests; how much of it is the web's own.
export type Rgb = readonly [number, number, number];

const BINS = 24;
/** The share of pixels that must be colourful for a cover to have a colour. */
const MIN_COLOURFUL = 0.03;
const MAX_SATURATION = 0.75;
/** How much of the cover goes into a ground at most (owner, 2026-12-22: "but make them subtler"). */
const SHARE = 0.16;
/** The player as the whole window is about one cover: it may take more of it. */
export const DEEP = 0.5;

export function contrast(a: Rgb, b: Rgb): number {
  const light = (c: Rgb): number => {
    const linear = (v: number): number => (v / 255 <= 0.04045 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4);
    return 0.2126 * linear(c[0]) + 0.7152 * linear(c[1]) + 0.0722 * linear(c[2]);
  };
  const [x, y] = [light(a), light(b)];
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
}

function hue([r, g, b]: Rgb, max: number, d: number): number {
  const h = max === r ? (g - b) / d : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
  return ((h * 60) + 360) % 360;
}

/** The cover's main vivid colour, from RGBA bytes; nothing for a grey one. A big vivid area beats a
 *  small one and a big dull one. */
export function pick(rgba: ArrayLike<number>): Rgb | undefined {
  const bins = Array.from({ length: BINS }, () => ({ w: 0, r: 0, g: 0, b: 0 }));
  let colourful = 0;
  for (let i = 0; i + 3 < rgba.length; i += 4) {
    const p: Rgb = [rgba[i] ?? 0, rgba[i + 1] ?? 0, rgba[i + 2] ?? 0];
    const [max, min] = [Math.max(...p), Math.min(...p)];
    const chroma = (max - min) / 255;
    if (chroma < 0.15 || max < 40 || min > 235) continue;
    colourful++;
    const bin = bins[Math.min(BINS - 1, Math.floor((hue(p, max, max - min) / 360) * BINS))];
    if (bin === undefined) continue;
    bin.w += chroma;
    bin.r += p[0] * chroma;
    bin.g += p[1] * chroma;
    bin.b += p[2] * chroma;
  }
  if (colourful === 0 || colourful / (rgba.length / 4) < MIN_COLOURFUL) return undefined;
  const best = bins.reduce((a, b) => (b.w > a.w ? b : a));
  return [best.r / best.w, best.g / best.w, best.b / best.w];
}

/** Its saturation capped, its lightness kept. */
function calmed(c: Rgb): Rgb {
  const [max, min] = [Math.max(...c) / 255, Math.min(...c) / 255];
  const mid = (max + min) / 2;
  const s = max === min ? 0 : (max - min) / (1 - Math.abs(2 * mid - 1));
  if (s <= MAX_SATURATION) return c;
  const k = MAX_SATURATION / s;
  return [mid * 255 + (c[0] - mid * 255) * k, mid * 255 + (c[1] - mid * 255) * k, mid * 255 + (c[2] - mid * 255) * k];
}

const mix = (a: Rgb, b: Rgb, share: number): Rgb => [a[0] + (b[0] - a[0]) * share, a[1] + (b[1] - a[1]) * share, a[2] + (b[2] - a[2]) * share];

/** `ground` with some of the cover in it: less of it where the words or the accent would get hard to
 *  read, and none where even a little would. */
export function tinted(cover: Rgb, ground: Rgb, ink: Rgb, accent: Rgb, most = SHARE): Rgb {
  for (let share = most; share > 0.01; share -= 0.02) {
    const out = mix(ground, calmed(cover), share);
    const soft = mix(out, ink, 0.7);
    if (contrast(ink, out) >= 7 && contrast(soft, out) >= 4.5 && contrast(accent, out) >= 4.5) return out;
  }
  return ground;
}
