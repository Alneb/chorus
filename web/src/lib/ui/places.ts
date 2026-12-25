// The places there are, for the side bar and for the line of them in the wide layout.
import { offline } from "../offline.svelte";
import { router, type Route } from "../router.svelte";
import { standing } from "../standing.svelte";
import type { IconName } from "./icons";

export type Place = readonly [Route, string, IconName];

export function mainPlaces(): Place[] {
  if (offline.away) return [[{ page: "home" }, "On this device", "keep"]];
  return [
    ...(standing.guest ? [] : [[{ page: "home" }, "Home", "home"] satisfies Place]),
    [{ page: "search" }, "Search", "search"],
    [{ page: "history" }, "History", "history"],
    ...(offline.available ? [[{ page: "device" }, "On this device", "keep"] satisfies Place] : []),
  ];
}

const PLAYLISTS: Place = [{ page: "playlists" }, "Playlists", "playlists"];

/** The playlists are last: in the side bar they stand under their place. */
export const libraryPlaces = (): Place[] => standing.guest ? [
  [{ page: "albums" }, "Albums", "albums"],
  [{ page: "artists" }, "Artists", "artists"],
  [{ page: "loved" }, "Loved songs", "heart"],
  PLAYLISTS,
] : [
  [{ page: "albums" }, "Albums", "albums"],
  [{ page: "artists" }, "Artists", "artists"],
  [{ page: "songs" }, "Songs", "songs"],
  [{ page: "loved" }, "Loved songs", "heart"],
  [{ page: "genres" }, "Genres", "genres"],
  [{ page: "composers" }, "Composers", "composers"],
  [{ page: "wanted" }, "Wanted", "wanted"],
  PLAYLISTS,
];

const PARTS: Partial<Record<Route["page"], readonly Route["page"][]>> = {
  history: ["stats", "map", "learned", "recap", "marks", "links"], genres: ["genre"], composers: ["composer"], playlists: ["playlist", "folder"],
};
/** A place stays lit on the pages inside it. */
export const current = (r: Route): boolean =>
  router.route.page === r.page || (standing.guest && r.page === "search" && router.route.page === "home") || (PARTS[r.page]?.includes(router.route.page) ?? false);
