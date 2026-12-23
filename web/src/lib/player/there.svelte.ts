// The shared player as the server tells it (CONNECT.md), for when another device plays: what was just
// asked of it shows at once, and its clock runs here between its reports.
import type { Shared } from "../live.svelte";
import { Playhead } from "./playhead";
import { Wish } from "./wish.svelte";

const TICK = 250;

export class There {
  view: Shared | undefined = $state.raw();
  readonly #turned = new Wish<boolean>();
  readonly #loud = new Wish<number>();
  readonly #head = new Playhead();
  #ticker: ReturnType<typeof setInterval> | undefined;

  get playing(): boolean {
    return this.#turned.over(this.view?.playing ?? false);
  }

  volume(unknown: number): number {
    return this.#loud.over(this.view?.volume ?? unknown);
  }

  turn(on: boolean): void {
    this.#turned.make(on);
    this.#head.turned(on, Date.now());
  }

  louder(percent: number): void {
    this.#loud.make(percent);
  }

  went(ms: number): void {
    this.#head.went(ms, Date.now());
  }

  /** What was just asked may have failed: what is true shows again. */
  drop(): void {
    this.#turned.drop();
    this.#loud.drop();
  }

  /** The server's word. Answers whether it is about another song. */
  told(view: Shared): boolean {
    const other = view.entry !== this.view?.entry;
    if (other) this.#head.reset();
    this.view = view;
    this.rest();
    return other;
  }

  /** The other device plays: `show` gets its place now and as it goes on. */
  follow(view: Shared, show: (ms: number) => void): void {
    this.#turned.heard(view.playing);
    if (view.volume !== null && view.volume !== undefined) this.#loud.heard(view.volume);
    this.#head.said(view.position_ms, view.playing, Date.now(), view.speed);
    const now = (): void => { show(this.#head.at(Date.now())); };
    now();
    if (view.playing) this.#ticker = setInterval(now, TICK);
  }

  rest(): void {
    clearInterval(this.#ticker);
  }
}
