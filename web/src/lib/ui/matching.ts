// Which commands the palette offers. Pure, so `npm test` covers it.
import type { Route } from "../router.svelte";
import { forGuest } from "../guest.ts";
import { plain } from "../search.ts";

/** Those whose name has every typed word at the start of one of its own. */
export function matching<C extends { label: string }>(all: readonly C[], typed: string): C[] {
  const asked = plain(typed).split(" ").filter((w) => w !== "");
  return all.filter((c) => {
    const words = plain(c.label).split(" ");
    return asked.every((a) => words.some((w) => w.startsWith(a)));
  });
}

/** The command whose name begins with what is typed: that is what Enter should do. */
export function begunWith<C extends { label: string }>(all: readonly C[], typed: string): C | undefined {
  const asked = plain(typed).trim();
  return asked === "" ? undefined : all.find((c) => plain(c.label).startsWith(asked));
}

/** The places this account may open: the library's care is a curator's, and a guest has a few pages. */
export function placesFor<P extends { to?: Route }>(places: readonly P[], who: { guest: boolean; curate: boolean; adds: boolean }): P[] {
  return places.filter(({ to }) => {
    if (to === undefined) return !who.guest;
    if (((to.page === "downloads" || to.page === "bandcamp") && !who.adds) || (to.page === "tidy" && !who.curate)) return false;
    return !who.guest || forGuest(to) === to;
  });
}
