// What becomes of a song's end when the server doesn't answer: the music waits for it. Pure, so
// `npm test` covers it. The apps keep the same rule (crates/chorus-client-core/src/player.rs).

/** Some ten minutes in all. */
export const TRIES = 60;

/** How long to wait before try number `n`, from 0. */
export function pauseBefore(n: number): number {
  return Math.min(1000 * 2 ** n, 10_000);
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
