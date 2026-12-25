// What the list that plays was started from, in words and with its page: the head of a phone's player says it, as the Android app's does.
import type { Schemas } from "../api/client";
import type { Source } from "../player/types";
import type { Route } from "../router.svelte";
import { albumTo } from "./links.ts";

export interface Origin {
  line: string;
  name: string;
  to: Route | undefined;
  /** Only where the song is from: the list itself is loose songs or a mix. */
  loose?: true;
}

type Song = Pick<Schemas["TrackDto"], "album" | "album_id">;

/** What is known at once: a playlist and an artist are still to be named (`originNamed.ts`). */
export function originOf(source: Source | undefined, song: Song, radio: string | undefined): Origin {
  if (radio !== undefined) return { line: "Radio", name: radio, to: undefined };
  switch (source?.kind) {
    case "library": return { line: "Playing from", name: "Your songs", to: { page: "songs" } };
    case "liked": return { line: "Playing from", name: "Loved songs", to: { page: "loved" } };
    case "search": return { line: "From a search", name: source.query, to: undefined };
    case "album":
    case "album_group": return { line: "From the album", name: song.album, to: albumTo(song.album_id) };
    case "playlist":
    case "artist":
    case "mix":
    case "tracks":
    case undefined: return { line: "On the album", name: song.album, to: albumTo(song.album_id), loose: true };
  }
}
