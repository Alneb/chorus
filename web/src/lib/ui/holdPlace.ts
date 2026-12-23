// Back returns to where a page was left. Its parts come in one after another, so the page is often too
// short at first, and what comes in above pushes the rest down: the place is held until the person moves.

/** What a person does to go elsewhere on the page. */
const MOVES = ["wheel", "touchstart", "pointerdown", "keydown"] as const;
/** After this the page is as long as it gets. */
const LONGEST = 15_000;

/** Puts `view` at `top` and holds it there. `held` is told the place while it is held, then `undefined`. */
export function holdPlace(view: HTMLElement, top: number, held: (top: number | undefined) => void): () => void {
  view.scrollTop = top;
  if (top <= 0) return () => undefined;
  held(top);
  const place = (): void => { view.scrollTop = top; };
  const grown = new ResizeObserver(place);
  const parts = (): void => { for (const part of view.children) grown.observe(part); };
  const added = new MutationObserver(() => {
    parts();
    place();
  });
  const stopped = new AbortController();
  const stop = (): void => {
    if (stopped.signal.aborted) return;
    stopped.abort();
    clearTimeout(over);
    grown.disconnect();
    added.disconnect();
    held(undefined);
  };
  const over = setTimeout(stop, LONGEST);
  parts();
  added.observe(view, { childList: true });
  for (const move of MOVES) window.addEventListener(move, stop, { capture: true, passive: true, signal: stopped.signal });
  return stop;
}
