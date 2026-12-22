// The sleep timer's rules, the same as the client core's (crates/chorus-client-core/src/sleep.rs): pause after a
// while, or when the song that plays ends. Pure: the page passes the time and what plays, `npm test` too.

/** Minutes, or the end of the song. */
export type Rest = number | "song";
export const RESTS: readonly Rest[] = [15, 30, 45, 60, 90, "song"];

/** Pause this long before a song's end, so the next one isn't heard starting. Longer than the page's look. */
const END_MARGIN = 400;

export interface Playing {
  song: string | undefined;
  /** Milliseconds left of it; `undefined`: its length isn't known. */
  left: number | undefined;
}

export interface Timer {
  readonly rest: Rest;
  /** When it pauses, by the same clock as `now`; or the song it waits for. */
  readonly until: number | string;
}

/** `rest` counted from `now`; `undefined` when there is no song to wait for. */
export function timer(rest: Rest, now: number, playing: Playing): Timer | undefined {
  if (rest !== "song") return { rest, until: now + rest * 60_000 };
  return playing.song === undefined ? undefined : { rest, until: playing.song };
}

/** Whether to pause now. A song that changed without its end being seen (skipped) counts as ended. */
export function due(t: Timer, now: number, playing: Playing): boolean {
  if (typeof t.until === "number") return now >= t.until;
  return playing.song !== t.until || (playing.left !== undefined && playing.left <= END_MARGIN);
}

/** "14 min", "after this song". */
export function left(t: Timer, now: number): string {
  return typeof t.until === "number" ? `${Math.max(1, Math.ceil((t.until - now) / 60_000)).toString()} min` : "after this song";
}
