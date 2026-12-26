// The places there are, for the side bar and for the line of them in the wide layout.
import { bandcamp } from "../bandcamp.svelte";
import { offline } from "../offline.svelte";
import { router, type Route } from "../router.svelte";
import type { IconName } from "./icons";

export type Place = readonly [Route, string, IconName];

export function mainPlaces(): Place[] {
  if (offline.away) return [[{ page: "home" }, "On this device", "keep"]];
  return [
    [{ page: "home" }, "Home", "home"],
    [{ page: "search" }, "Search", "search"],
    [{ page: "history" }, "History", "history"],
    ...(offline.available ? [[{ page: "device" }, "On this device", "keep"] satisfies Place] : []),
  ];
}

/** The library's places everybody uses. */
const LIBRARY: readonly Place[] = [
  [{ page: "albums" }, "Albums", "albums"],
  [{ page: "artists" }, "Artists", "artists"],
  [{ page: "songs" }, "Songs", "songs"],
  [{ page: "loved" }, "Loved songs", "heart"],
];

/** Those the side bar keeps under "More", so that the playlists have its room. */
const MORE: readonly Place[] = [
  [{ page: "genres" }, "Genres", "genres"],
  [{ page: "composers" }, "Composers", "composers"],
  [{ page: "wanted" }, "Wanted", "wanted"],
];

export const PLAYLISTS: Place = [{ page: "playlists" }, "Playlists", "playlists"];

/** Only for who connected an account there; the others find it in the settings. */
const bought = (): Place[] => (bandcamp.mine ? [[{ page: "bandcamp" }, "Bandcamp purchases", "down"]] : []);

export const sidePlaces = { library: (): Place[] => [...LIBRARY, ...bought()], more: MORE };

export const libraryPlaces = (): Place[] => [...LIBRARY, ...bought(), ...MORE, PLAYLISTS];

const PARTS: Partial<Record<Route["page"], readonly Route["page"][]>> = {
  history: ["stats", "map", "learned", "recap", "marks", "links"], genres: ["genre"], composers: ["composer"], playlists: ["playlist", "folder"],
};
/** A place stays lit on the pages inside it. */
export const current = (r: Route): boolean =>
  router.route.page === r.page || (PARTS[r.page]?.includes(router.route.page) ?? false);
