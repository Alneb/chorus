// Whether the server still speaks on the event socket. A page never sees the socket's own pings, so a connection
// that died without a word (a laptop that slept, a phone that changed networks) looked open for minutes.

/** The server says that it is there every ten seconds: three times unheard is gone. */
const SILENCE = 30_000;

export class Pulse {
  #heard: number | undefined;
  #speaks = false;

  /** A new connection; what the one before did says nothing about it. */
  opened(): void {
    this.#heard = undefined;
    this.#speaks = false;
  }

  /** Something came. `alive`: the message sent for this alone, which an older server doesn't have. */
  beat(now: number, alive: boolean): void {
    this.#heard = now;
    this.#speaks ||= alive;
  }

  isGone(now: number): boolean {
    return this.#speaks && this.#heard !== undefined && now - this.#heard > SILENCE;
  }
}
