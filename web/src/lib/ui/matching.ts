// Which commands the palette offers. Pure, so `npm test` covers it.
import type { Route } from "../router.svelte";
import { forGuest } from "../guest.ts";

const plain = (s: string): string => s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();

/** Those whose name has every typed word at the start of one of its own. */
export function matching<C extends { label: string }>(all: readonly C[], typed: string): C[] {
  const asked = plain(typed).split(/\s+/).filter((w) => w !== "");
  return all.filter((c) => {
    const words = plain(c.label).split(/[\s:]+/);
    return asked.every((a) => words.some((w) => w.startsWith(a)));
  });
}

/** The places this account may open: the library's care is a curator's, and a guest has a few pages. */
export function placesFor<P extends { to?: Route }>(places: readonly P[], who: { guest: boolean; curate: boolean }): P[] {
  return places.filter(({ to }) => {
    if (to === undefined) return !who.guest;
    if ((to.page === "downloads" || to.page === "tidy") && !who.curate) return false;
    return !who.guest || forGuest(to, false) === to;
  });
}
