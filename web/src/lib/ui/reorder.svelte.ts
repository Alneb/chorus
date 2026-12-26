// Dragging a row by its handle to another place of its list, with a finger or a mouse: the row goes
// with the pointer, the others make room, and the list scrolls near its edges. For lists whose rows
// all have one height (the queue, a playlist). HTML5 dragging, which takes songs to other places with
// a mouse, is drag.svelte.ts; a touch screen has none.

interface Options {
  /** The element the rows are placed in, the first row at its top. */
  list: () => HTMLElement | undefined;
  height: () => number;
  count: () => number;
  /** The first place a row may go to. */
  first?: number;
  /** A row is held from now on, so the list mustn't change under it; or it was let go where it was. */
  holds?: (on: boolean) => void;
  /** Let go at another place (as the list looks then). */
  done: (from: number, to: number) => void;
}

/** How near an edge scrolls, and the most it scrolls in a frame. */
const EDGE = 72;
const FASTEST = 16;

/** A tick in the hand, where the device has one. */
const buzz = (ms: number): void => {
  if ("vibrate" in navigator) navigator.vibrate(ms);
};

export class Reorder {
  /** The row held, where it would go, and where its top is in the list now. */
  from: number | undefined = $state();
  to = $state(0);
  top = $state(0);
  readonly #of: Options;
  #grip = 0;
  #y = 0;
  #frame: number | undefined;

  constructor(of: Options) {
    this.#of = of;
  }

  /** How far row `i` moves aside while another one is held. */
  aside(i: number): number {
    const from = this.from;
    if (from === undefined || i === from) return 0;
    if (from < i && i <= this.to) return -this.#of.height();
    if (this.to <= i && i < from) return this.#of.height();
    return 0;
  }

  grab(e: PointerEvent, i: number): void {
    const list = this.#of.list();
    const handle = e.currentTarget;
    if (list === undefined || !(handle instanceof HTMLElement) || e.button !== 0 || this.from !== undefined) return;
    e.preventDefault();
    e.stopPropagation();
    handle.setPointerCapture(e.pointerId);
    this.#of.holds?.(true);
    this.#y = e.clientY;
    this.#grip = e.clientY - list.getBoundingClientRect().top - i * this.#of.height();
    this.from = this.to = i;
    this.#place();
    buzz(12);
    const over = (how: boolean): void => {
      handle.removeEventListener("pointermove", moved);
      handle.removeEventListener("pointerup", up);
      handle.removeEventListener("pointercancel", lost);
      if (this.#frame !== undefined) cancelAnimationFrame(this.#frame);
      this.#frame = undefined;
      const { from, to } = this;
      this.from = undefined;
      if (how && from !== undefined && from !== to) this.#of.done(from, to);
      else this.#of.holds?.(false);
    };
    const moved = (m: PointerEvent): void => {
      this.#y = m.clientY;
      this.#place();
    };
    const up = (): void => { over(true); };
    const lost = (): void => { over(false); };
    handle.addEventListener("pointermove", moved);
    handle.addEventListener("pointerup", up);
    handle.addEventListener("pointercancel", lost);
    this.#frame = requestAnimationFrame(this.#scroll);
  }

  #place(): void {
    const list = this.#of.list();
    if (list === undefined) return;
    const height = this.#of.height();
    const first = this.#of.first ?? 0;
    const last = this.#of.count() - 1;
    this.top = Math.max(first * height, Math.min(last * height, this.#y - list.getBoundingClientRect().top - this.#grip));
    const to = Math.max(first, Math.min(last, Math.round(this.top / height)));
    if (to !== this.to) buzz(4);
    this.to = to;
  }

  #scroll = (): void => {
    const view = this.#of.list()?.closest("[data-view]");
    if (view !== null && view !== undefined) {
      const at = view.getBoundingClientRect();
      const up = at.top + EDGE - this.#y;
      const down = this.#y - (at.bottom - EDGE);
      const by = up > 0 ? -Math.min(1, up / EDGE) : down > 0 ? Math.min(1, down / EDGE) : 0;
      if (by !== 0) {
        view.scrollTop += by * FASTEST;
        this.#place();
      }
    }
    this.#frame = requestAnimationFrame(this.#scroll);
  };
}
