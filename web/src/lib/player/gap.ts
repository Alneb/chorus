// What was done for the next song since the last one ended, for the server's log should it come late.
import { live } from "../live.svelte";
import { gapSaid } from "./onward";

const MOST = 12;

export class Gap {
  #ended: number | undefined;
  #steps: string[] = [];

  /** The song is over. */
  opens(): void {
    this.#ended = Date.now();
  }

  /** `what` was done or went wrong for the next song. */
  note(what: string): void {
    if (this.#steps.length >= MOST) return;
    const when = this.#ended === undefined ? "before the end" : `after ${((Date.now() - this.#ended) / 1000).toFixed(1)} s`;
    this.#steps.push(`${what} ${when}${document.visibilityState === "hidden" ? " (hidden)" : ""}`);
  }

  /** The next song sounds, or the page goes: a late one is told. */
  closes(): void {
    const [ended, steps] = [this.#ended, this.#steps];
    this.#ended = undefined;
    this.#steps = [];
    const said = ended === undefined ? undefined : gapSaid(ended, Date.now(), steps);
    if (said !== undefined) live.send({ type: "trouble", what: said });
  }
}
