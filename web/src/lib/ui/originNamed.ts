import { artist, playlists } from "../data";
import type { Source } from "../player/types";
import { artistTo } from "./links";
import type { Origin } from "./origin";

/** The playlist or artist the list was started from; `undefined` for other lists, or when it is gone. */
export async function named(source: Source | undefined): Promise<Origin | undefined> {
  if (source?.kind === "playlist") {
    const found = (await playlists()).playlists.find((p) => p.id === source.id);
    return found && { line: "From the playlist", name: found.name, to: { page: "playlist", id: source.id } };
  }
  if (source?.kind === "artist") return { line: "From the artist", name: (await artist(source.id)).artist.name, to: artistTo(source.id) };
  return undefined;
}
