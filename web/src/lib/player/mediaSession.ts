// What the browser and the system show of the song, and their media keys and lock screen.
import type { Track } from "../data";
import { act, ACTIONS, artwork, placeOf, type Keys } from "./keys";

export interface Shown {
  track: Track | undefined;
  playing: boolean;
  /** The queue is on a song whose names may not be known yet. */
  between: boolean;
}

export class SystemControls {
  readonly #session = "mediaSession" in navigator ? navigator.mediaSession : undefined;
  /** The song the browser was told of. */
  #described: Track | undefined;

  listen(keys: Keys): void {
    for (const action of ACTIONS) {
      try {
        this.#session?.setActionHandler(action, (d) => { act(keys, action, d); });
      } catch {
        // This browser doesn't know that key.
      }
    }
  }

  describe({ track, playing, between }: Shown): void {
    const session = this.#session;
    if (session === undefined) return;
    // Between two songs the session stays. Plasma gives the keys to the last player that played for as
    // long as it stays registered, else to the first it finds.
    if (track === undefined && !between) {
      session.metadata = null;
      session.playbackState = "none";
      this.#described = undefined;
      return;
    }
    // Set again it would be loaded again.
    if (track !== undefined && this.#described !== track) {
      this.#described = track;
      const { title, artist, album, cover_url } = track;
      session.metadata = new MediaMetadata({ title, artist, album, artwork: artwork(cover_url, window.location.href) });
    }
    session.playbackState = playing ? "playing" : "paused";
  }

  /** Where the song is: the browser counts on from there by itself. */
  place(position: number, duration: number, speed: Parameters<typeof placeOf>[2]): void {
    if (this.#session === undefined || !("setPositionState" in this.#session)) return;
    this.#session.setPositionState(placeOf(position, duration, speed));
  }
}
