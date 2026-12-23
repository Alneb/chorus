// Only a real tap or click counts on what is easily pressed by accident: not the end of a drag or a
// swipe, nor of a finger that rested or stopped a moving list.
import type { Attachment } from "svelte/attachments";

interface Press {
  x: number;
  y: number;
  ms: number;
  /** How far the list around it was scrolled. */
  top: number;
}

const STRAYS = 8;
const RESTS = 600;

/** Whether what went down at `from` and came up at `to` was a tap. */
export const isTap = (from: Press, to: Press): boolean =>
  Math.hypot(to.x - from.x, to.y - from.y) <= STRAYS && to.ms - from.ms <= RESTS && Math.abs(to.top - from.top) <= STRAYS;

/** Clicks in `el` that weren't taps go no further. `list` is what scrolls around it. */
export const onlyTaps = (list: string): Attachment<HTMLElement> => (el) => {
  let from: Press | undefined;
  let strayed = false;
  const at = (e: PointerEvent | MouseEvent): Press => ({ x: e.clientX, y: e.clientY, ms: e.timeStamp, top: el.closest(list)?.scrollTop ?? 0 });
  const down = (e: PointerEvent): void => {
    from = at(e);
    strayed = false;
  };
  const move = (e: PointerEvent): void => {
    if (from !== undefined && Math.hypot(e.clientX - from.x, e.clientY - from.y) > STRAYS) strayed = true;
  };
  const click = (e: MouseEvent): void => {
    // The keyboard's clicks have no press before them.
    if (e.detail === 0 || from === undefined || (!strayed && isTap(from, at(e)))) return;
    e.preventDefault();
    e.stopPropagation();
  };
  el.addEventListener("pointerdown", down);
  el.addEventListener("pointermove", move);
  el.addEventListener("click", click, { capture: true });
  return () => {
    el.removeEventListener("pointerdown", down);
    el.removeEventListener("pointermove", move);
    el.removeEventListener("click", click, { capture: true });
  };
};
