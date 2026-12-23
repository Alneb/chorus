// What becomes of a song's end when the server doesn't answer: the music waits for it. Pure, so
// `npm test` covers it. The apps keep the same rule (crates/chorus-client-core/src/player.rs).

/** Some ten minutes in all. */
export const TRIES = 60;

/** How long to wait before try number `n`, from 0. */
export function pauseBefore(n: number): number {
  return Math.min(1000 * 2 ** n, 10_000);
}

/** What the music waits for once "pause" was pressed: it isn't asked for again by itself, only when "play" is. */
export function untilPlay<W extends { timer: ReturnType<typeof setTimeout> | undefined }>(waits: W): W {
  clearTimeout(waits.timer);
  return { ...waits, timer: undefined };
}

/** A song loaded to come next that failed this often waits for its turn, when it is asked for once more. */
export const PREPARES = 3;

/** Silence between two songs that is worth telling the server's log about. */
const GAP = 4000;

/** What happened between a song's end and the next one's first sound: `undefined` when it came in time. */
export function gapSaid(ended: number, sounded: number, steps: readonly string[]): string | undefined {
  const ms = sounded - ended;
  if (ms < GAP) return undefined;
  return [`the next song came ${(ms / 1000).toFixed(1)} s after the end`, ...steps].join("; ");
}

/** This near its end a song has ended. */
const NEAR_END = 1000;

/** At its end, or as good as. */
export function atEnd(at: number, duration: number | null | undefined): boolean {
  return duration !== null && duration !== undefined && duration > 0 && at + NEAR_END >= duration;
}

/** Where a song asked for at `at` begins: one handed over past its end (another device counted on) from its start. */
export function startAt(at: number, duration: number | null | undefined): number {
  return atEnd(at, duration) ? 0 : at;
}

/** How long a song may wait for its audio before it counts as broken: at its very end there is nothing left to wait for. */
export function patience(at: number, duration: number): number {
  return atEnd(at, duration) ? 5000 : 45_000;
}

/** Whether `ms` lies within what can be sought in; a song's own length and the one it is listed with differ a little. */
export function reaches(ranges: Pick<TimeRanges, "length" | "end">, ms: number): boolean {
  return ranges.length > 0 && ms / 1000 <= ranges.end(ranges.length - 1) + 2;
}
