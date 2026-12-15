// Whether the player waits for sound after what just happened to it: the one rule for the waiting
// words ("Asking YouTube Music…", "Buffering 40%"). Pure, so `npm test` covers it.

export type SoundEvent =
  /** A song was put on, or asked for again after its stream broke. */
  | "put"
  /** The element ran out of audio. */
  | "stalled"
  | "sounds"
  /** Paused, here or from another device, also while the song still loads. */
  | "paused"
  /** The browser wants a click before it plays sound. */
  | "refused"
  /** The song failed for good, or none is on. */
  | "silent";

export function waitsAfter(event: SoundEvent): boolean {
  return event === "put" || event === "stalled";
}
