// A swipe that the thing under the finger follows: down to close the player, aside for the next song.
// It starts once the finger has clearly gone one way that is taken, so taps and the other way's
// scrolling stay what they are (`touch-action` in the element's style says which way the browser keeps).
import type { Attachment } from "svelte/attachments";

export type Way = "up" | "down" | "left" | "right";

export interface Pull {
  begin: () => void;
  /** The finger is `far` px along. */
  to: (far: number) => void;
  /** It let go: `meant` when the swipe counts (its way's act follows). */
  end: (meant: boolean) => void;
}

interface Options {
  /** What a swipe that way does; a way that isn't here isn't taken. */
  ways: Partial<Record<Way, () => void>>;
  /** What moves with the finger; the element itself when left out, nothing when `null`. */
  moves?: () => HTMLElement | null;
  /** How far it goes of the finger's way: 1 all of it. */
  share?: number;
  /** Something else follows the finger that way, from where it starts to what becomes of it. */
  pulls?: Partial<Record<Way, Pull>>;
  /** It goes away these ways, so it doesn't spring back first; aside it goes on out of sight. */
  leaves?: readonly Way[];
  off?: () => boolean;
}

/** The finger is going somewhere; it has gone far enough; it was fast enough (px per ms). */
const STARTS = 10;
const FAR = 90;
const FAST = 0.5;
const THROUGH = "cubic-bezier(0.2, 0, 0, 1)";

/** Which way a finger went, when one way clearly leads. */
export function wayOf(x: number, y: number): Way | undefined {
  if (Math.hypot(x, y) < STARTS) return undefined;
  if (Math.abs(x) > Math.abs(y) * 1.3) return x < 0 ? "left" : "right";
  if (Math.abs(y) > Math.abs(x) * 1.3) return y < 0 ? "up" : "down";
  return undefined;
}

/** Whether a swipe that ended `far` along its way after `ms`, at `speed` at the end, is meant. */
export const meant = (far: number, speed: number): boolean => far > FAR || (far > STARTS * 2 && speed > FAST);

export function swipe({ ways, moves, share = 1, pulls, leaves = [], off }: Options): Attachment<HTMLElement> {
  return (el) => {
    let start: { x: number; y: number; id: number } | undefined;
    let way: Way | undefined;
    let last = { at: 0, far: 0 };
    let speed = 0;
    const target = (): HTMLElement | null => (moves === undefined ? el : moves());

    const down = (e: PointerEvent): void => {
      if (e.pointerType === "mouse" || !e.isPrimary || off?.() === true) return;
      // A slider and a row's handle have their own use of the finger.
      if (e.target instanceof Element && e.target.closest("input, [data-grip]") !== null) return;
      start = { x: e.clientX, y: e.clientY, id: e.pointerId };
      way = undefined;
      speed = 0;
    };
    const move = (e: PointerEvent): void => {
      if (e.pointerId !== start?.id) return;
      const [x, y] = [e.clientX - start.x, e.clientY - start.y];
      if (way === undefined) {
        const going = wayOf(x, y);
        if (going === undefined) return;
        if (ways[going] === undefined) {
          start = undefined;
          return;
        }
        way = going;
        last = { at: e.timeStamp, far: 0 };
        el.setPointerCapture(e.pointerId);
        pulls?.[way]?.begin();
      }
      const far = Math.max(0, { up: -y, down: y, left: -x, right: x }[way]);
      const ms = e.timeStamp - last.at;
      if (ms > 0) speed = (far - last.far) / ms;
      last = { at: e.timeStamp, far };
      const pull = pulls?.[way];
      if (pull !== undefined) {
        pull.to(far);
        return;
      }
      const t = target();
      if (t !== null) {
        t.style.transition = "none";
        const by = `${String((way === "up" || way === "left" ? -far : far) * share)}px`;
        t.style.translate = way === "up" || way === "down" ? `0 ${by}` : by;
      }
    };
    const back = (): void => {
      const t = target();
      if (t === null) return;
      t.style.transition = `translate 0.2s ${THROUGH}`;
      t.style.translate = "0 0";
      setTimeout(() => { t.style.transition = t.style.translate = ""; }, 220);
    };
    const up = (e: PointerEvent): void => {
      if (e.pointerId !== start?.id) return;
      start = undefined;
      const went = way;
      way = undefined;
      if (went === undefined) return;
      // The tap that would follow isn't one.
      el.addEventListener("click", (c) => { c.preventDefault(); c.stopPropagation(); }, { capture: true, once: true, signal: AbortSignal.timeout(60) });
      const go = meant(last.far, speed);
      const pull = pulls?.[went];
      if (pull !== undefined) pull.end(go);
      else if (go && leaves.includes(went)) {
        const t = target();
        if (t !== null && (went === "left" || went === "right")) {
          t.style.transition = `translate 0.16s ${THROUGH}`;
          t.style.translate = went === "left" ? "-110%" : "110%";
        }
        // Still here after all: back in its place.
        setTimeout(() => { if (t?.isConnected === true) back(); }, went === "down" ? 400 : 1500);
      }
      else back();
      if (go) ways[went]?.();
    };
    const lost = (): void => {
      const pull = way === undefined ? undefined : pulls?.[way];
      if (pull !== undefined) pull.end(false);
      else if (way !== undefined) back();
      start = way = undefined;
    };
    el.addEventListener("pointerdown", down);
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", lost);
    return () => {
      el.removeEventListener("pointerdown", down);
      el.removeEventListener("pointermove", move);
      el.removeEventListener("pointerup", up);
      el.removeEventListener("pointercancel", lost);
    };
  };
}
