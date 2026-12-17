// A guest account (docs/design/GUESTS.md): it finds songs, plays them and keeps them in lists of its
// own, and the server answers 403 to everything made from the library. So a guest is never led there:
// these are its pages, and any other address shows Search.
import type { Route } from "./router.svelte";

const PAGES: ReadonlySet<Route["page"]> = new Set(["search", "found", "loved", "playlists", "playlist", "folder", "history", "now", "settings", "device", "lost"]);

/** The page a guest sees at this address. Home is made from the library; without the server it is this
 *  device's music (`away`), which is theirs. */
export function forGuest(route: Route, away: boolean): Route {
  return PAGES.has(route.page) || (route.page === "home" && away) ? route : { page: "search" };
}

/** Where a name leads for a guest: an artist has a page by name only, songs and albums of the library none. */
export function guestLink(to: Route | undefined, artist?: string): Route | undefined {
  if (artist !== undefined && artist !== "") return { page: "found", what: "artist", at: `name:${artist}` };
  return to !== undefined && PAGES.has(to.page) ? to : undefined;
}
