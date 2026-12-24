// The music needs the server, which doesn't answer: asked again until it does, or until somebody
// presses play.
import { notices } from "../notices.svelte";
import { unreached } from "../trouble";
import { pauseBefore, TRIES, untilPlay } from "./onward";

interface Waits {
  again: () => Promise<void>;
  tries: number;
  /** None: only a press goes on. */
  timer: ReturnType<typeof setTimeout> | undefined;
}

export class ServerAway {
  #waits: Waits | undefined;
  readonly #goOn: () => void;

  constructor(goOn: () => void) {
    this.#goOn = goOn;
  }

  get waiting(): boolean {
    return this.#waits !== undefined;
  }

  /** It goes on by itself. */
  get soon(): boolean {
    return this.#waits?.timer !== undefined;
  }

  wait(tries: number, again: () => Promise<void>): void {
    if (tries === 0) notices.say(`${unreached()} The music goes on when it is back.`);
    if (tries === TRIES) notices.say(`${unreached()} Press play to try again.`);
    this.#waits = tries === TRIES ? { again, tries: 0, timer: undefined } : { again, tries, timer: setTimeout(this.#goOn, pauseBefore(tries)) };
  }

  /** Paused: it doesn't start by itself when the server is back. */
  hold(): void {
    if (this.#waits !== undefined) this.#waits = untilPlay(this.#waits);
  }

  /** What was waited for, which is then no longer waited for. */
  take(): Pick<Waits, "again" | "tries"> | undefined {
    const waits = this.#waits;
    clearTimeout(waits?.timer);
    this.#waits = undefined;
    return waits;
  }
}
