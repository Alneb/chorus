// What the browser does to the sound: songs that run into each other and the equaliser. The same choices, curves and
// rules as the client core's engine (crates/chorus-client-core/src/audio/sound.rs). Pure, but for `Equaliser`.

/** Seconds; 0 is off. */
export const CROSSFADES = [0, 2, 4, 6, 8, 10, 12] as const;

/** In percent of how it was recorded; the pitch stays. */
export const SPEEDS = [50, 75, 100, 125, 150, 175, 200] as const;

const CENTRES = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16_000] as const;
type Bands = readonly number[];
export interface Preset { name: string; bands: Bands }

/** Each band's gain in dB. */
export const PRESETS = [
  { name: "Off", bands: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0] },
  { name: "More bass", bands: [6, 5, 4, 2, 0, 0, 0, 0, 0, 0] },
  { name: "More treble", bands: [0, 0, 0, 0, 0, 1, 2, 4, 5, 6] },
  { name: "Voices forward", bands: [-3, -2, -1, 1, 3, 4, 3, 1, 0, -1] },
  { name: "Quiet listening", bands: [6, 5, 2, 0, -1, 0, 1, 2, 4, 5] },
  { name: "Bright headphones, tamed", bands: [2, 2, 1, 0, 0, 0, -1, -3, -4, -2] },
] as const satisfies readonly Preset[];

interface Place {
  album_id: string;
  disc?: number | null;
  number?: number | null;
}

/** `b` comes right after `a` on their album: such songs join as they were recorded, never mixed. */
export const leadsInto = (a: Place, b: Place): boolean =>
  a.album_id === b.album_id && (a.disc ?? null) === (b.disc ?? null) && typeof a.number === "number" && a.number + 1 === b.number;

/** Whether the next song starts now, `left` ms before the end of one of `duration` ms. A short song isn't mixed away. */
export const startsNow = (left: number, duration: number, seconds: number): boolean =>
  seconds > 0 && left > 0 && left <= seconds * 1000 && duration >= seconds * 3000;

/** How loud the old and the new song are, `done` (0 to 1) of the way: together always equally strong. */
export function mixed(done: number): { old: number; now: number } {
  const angle = (Math.min(1, Math.max(0, done)) * Math.PI) / 2;
  return { old: Math.cos(angle), now: Math.sin(angle) };
}

/** Turned down by the largest boost, so that a boosted band can't clip. */
export const preamp = (bands: Bands): number => 10 ** (-Math.max(0, ...bands) / 20);

/** Ten filters between the audio elements and the speakers; made the first time a curve is chosen. */
export class Equaliser {
  #context: AudioContext | undefined;
  #before: GainNode | undefined;
  #filters: BiquadFilterNode[] = [];

  readonly #sounds: () => readonly HTMLAudioElement[];

  constructor(sounds: () => readonly HTMLAudioElement[]) {
    this.#sounds = sounds;
  }

  tune(bands: Bands): void {
    if (this.#context === undefined) {
      if (bands.every((b) => b === 0)) return;
      this.#wire();
    }
    if (this.#before !== undefined) this.#before.gain.value = preamp(bands);
    this.#filters.forEach((f, i) => { f.gain.value = bands[i] ?? 0; });
  }

  /** A browser lets the context sound only after a click, as the elements. */
  wake(): void {
    if (this.#context?.state === "suspended") void this.#context.resume().catch(() => undefined);
  }

  #wire(): void {
    const context = new AudioContext({ latencyHint: "playback" });
    const before = context.createGain();
    // An element stays wired to its context for good.
    for (const s of this.#sounds()) context.createMediaElementSource(s).connect(before);
    let last: AudioNode = before;
    this.#filters = CENTRES.map((centre) => {
      const f = new BiquadFilterNode(context, { type: "peaking", frequency: centre, Q: Math.SQRT2 });
      last.connect(f);
      last = f;
      return f;
    });
    last.connect(context.destination);
    this.#context = context;
    this.#before = before;
  }
}
