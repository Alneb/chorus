// The files whose tags are to be edited together: songs picked in any list, or files picked under Tidy up, where they
// are shown.
import type { Schemas } from "./api/client";
import type { Track } from "./data";

export type FilesOf = Schemas["FilesOf"];

/** What was picked, and what to call it. */
export interface Picked {
  of: readonly [FilesOf, ...FilesOf[]];
  says: string;
}

class Tagging {
  picked: Picked | undefined = $state.raw();

  /** `album`: the songs are a whole one: its own files, not its songs' copies on other albums. */
  songs(songs: readonly Track[], album?: FilesOf): void {
    const [first, ...others] = [...new Set(songs.map((t) => t.recording))].map((id): FilesOf => ({ kind: "recording", id }));
    if (first === undefined) return;
    const titles = songs.slice(0, 3).map((t) => t.title).join(", ");
    const says = `${songs.length.toLocaleString()} ${songs.length === 1 ? "song" : "songs"}: ${titles}${songs.length > 3 ? "…" : ""}`;
    this.picked = { of: album === undefined ? [first, ...others] : [album], says };
  }

  files(of: FilesOf, says: string): void {
    this.picked = { of: [of], says };
  }

  clear(): void {
    this.picked = undefined;
  }
}

export const tagging = new Tagging();
