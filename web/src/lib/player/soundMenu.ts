// What the browser's player offers of the sound, and what was chosen (kept in this browser).
import { prefs } from "../prefs.svelte";
import { canMix } from "./deck";
import { CROSSFADES, PRESETS, SPEEDS } from "./effects";
import type { SoundMenu } from "./sound";

const OFF = "Off";

export function soundMenu(): SoundMenu {
  return {
    level: { names: [OFF, "Every song about as loud"], now: prefs.levelling ? 1 : 0 },
    crossfade: { names: canMix ? CROSSFADES.map((s) => (s === 0 ? OFF : `${s.toString()} seconds`)) : [OFF], now: canMix ? Math.max(0, CROSSFADES.findIndex((s) => s === prefs.crossfade)) : 0 },
    equaliser: { names: PRESETS.map((p) => p.name), now: Math.max(0, PRESETS.findIndex((p) => p.name === prefs.equaliser)) },
    speed: { names: SPEEDS.map((s) => `${(s / 100).toString()}×`), now: Math.max(0, SPEEDS.findIndex((s) => s === prefs.speed)) },
  };
}

export function chooseSound(kind: keyof SoundMenu, which: number): void {
  if (kind === "level") prefs.levelling = which > 0;
  else if (kind === "crossfade") prefs.crossfade = CROSSFADES[which] ?? 0;
  else if (kind === "speed") prefs.speed = SPEEDS[which] ?? 100;
  else prefs.equaliser = PRESETS[which]?.name ?? PRESETS[0].name;
}

export const equaliserBands = (): (typeof PRESETS)[number]["bands"] => (PRESETS.find((p) => p.name === prefs.equaliser) ?? PRESETS[0]).bands;
