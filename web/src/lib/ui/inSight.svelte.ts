// Only the rows in sight exist, so a list of 10,000 scrolls like one of ten: which ones those are,
// for a list of rows of one height somewhere inside a scrolling `[data-view]`.

interface Options {
  list: () => HTMLElement | undefined;
  height: () => number;
  count: () => number;
  /** Near the end of the rows: load more. */
  end?: (() => void) | undefined;
}

/** Rows kept ready on each side of what is seen. */
const READY = 8;

export class InSight {
  first = $state(0);
  last = $state(40);

  /** Called while a component starts: it follows the list until the component goes. */
  constructor({ list, height, count, end }: Options) {
    $effect(() => {
      const el = list();
      const view = el?.closest("[data-view]");
      if (el === undefined || view === null || view === undefined) return;
      const [total, row] = [count(), height()];
      const look = (): void => {
        const above = view.getBoundingClientRect().top - el.getBoundingClientRect().top;
        this.first = Math.max(0, Math.floor(above / row) - READY);
        this.last = Math.max(0, Math.min(total, Math.ceil((above + view.clientHeight) / row) + READY));
        if (this.last >= total - 20) end?.();
      };
      look();
      view.addEventListener("scroll", look, { passive: true });
      const size = new ResizeObserver(look);
      size.observe(view);
      return () => {
        view.removeEventListener("scroll", look);
        size.disconnect();
      };
    });
  }
}
