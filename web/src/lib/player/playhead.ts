// Where the song is, between the reports of whoever plays it. Pure, told the time. Reports are late
// by a connection's delay, each time a little different: following every one made the position
// jump back and forth, and a seek snap back to where the song was before it.

/** A report this close to where we are is the same place, heard late. */
const NEAR_MS = 1500;
/** How much of a small difference each report takes away. */
const PULL = 0.25;
/** What the user just did is shown for this long while the reports still say otherwise. */
export const HOLD_MS = 2500;

export class Playhead {
  #ms = 0;
  #when = 0;
  #moves = false;
  /** Percent of the clock: a song may play faster or slower. */
  #speed = 100;
  #heldUntil = 0;

  at(now: number): number {
    return this.#ms + (this.#moves ? ((now - this.#when) * this.#speed) / 100 : 0);
  }

  /** The player said it was at `ms` just now. */
  said(ms: number, moves: boolean, now: number, speed = 100): void {
    const shown = this.at(now);
    this.#speed = speed;
    const near = Math.abs(ms - shown) < NEAR_MS;
    if (near) this.#heldUntil = 0;
    if (!near && now < this.#heldUntil) {
      // From before the seek reached the player.
      this.#put(shown, moves, now);
      return;
    }
    const smooth = near && moves && this.#moves;
    this.#put(smooth ? shown + (ms - shown) * PULL : ms, moves, now);
  }

  /** The user went to `ms`: there at once, whatever the next reports say. */
  went(ms: number, now: number): void {
    this.#put(ms, this.#moves, now);
    this.#heldUntil = now + HOLD_MS;
  }

  /** Another song is on: nothing of the last one counts. */
  reset(): void {
    this.#heldUntil = 0;
    this.#put(0, false, 0);
  }

  /** It started or stopped moving here, before the player said so. */
  turned(moves: boolean, now: number): void {
    this.#put(this.at(now), moves, now);
  }

  #put(ms: number, moves: boolean, now: number): void {
    this.#ms = ms;
    this.#when = now;
    this.#moves = moves;
  }
}
