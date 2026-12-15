// What the user just asked of a player that answers later (another device, the core): shown at once,
// until the player says the same, refuses, or too long passed.
import { HOLD_MS } from "./playhead";

export class Wish<T> {
  #wished: { value: T } | undefined = $state.raw();
  #timer: ReturnType<typeof setTimeout> | undefined;

  make(value: T): void {
    this.#wished = { value };
    clearTimeout(this.#timer);
    this.#timer = setTimeout(this.drop, HOLD_MS);
  }

  /** What to show while the player says `real`. */
  over(real: T): T {
    return this.#wished === undefined ? real : this.#wished.value;
  }

  /** The player says `real`. */
  heard(real: T): void {
    if (this.#wished?.value === real) this.drop();
  }

  readonly drop = (): void => {
    clearTimeout(this.#timer);
    this.#wished = undefined;
  };
}
