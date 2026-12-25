// A guest account (docs/design/GUESTS.md): it finds songs, plays them and puts them in lists of its
// own, keeps none on a device, and the server answers 403 to everything made from the library. So a guest is never led there:
// these are its pages, and any other address shows Search.
import type { Route } from "./router.svelte";

const PAGES: ReadonlySet<Route["page"]> = new Set(["home", "search", "found", "albums", "artists", "loved", "playlists", "playlist", "folder", "history", "learned", "now", "settings", "lost"]);

/** The page a guest sees at this address. */
export function forGuest(route: Route): Route {
  return PAGES.has(route.page) ? route : { page: "search" };
}

/** Where a name leads for a guest: an artist has a page by name only, songs and albums of the library none. */
export function guestLink(to: Route | undefined, artist?: string): Route | undefined {
  if (artist !== undefined && artist !== "") return { page: "found", what: "artist", at: `name:${artist}` };
  return to !== undefined && PAGES.has(to.page) ? to : undefined;
}
