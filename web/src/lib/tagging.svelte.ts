// The songs whose files' tags are to be edited together: picked in any list, shown under Tidy up.
import type { Track } from "./data";
import type { Ref } from "./tidy";

class Tagging {
  songs: readonly Track[] = $state.raw([]);
  /** The album they are, where they are a whole one: its own files, not its songs' copies on other albums. */
  album: Ref | undefined = $state.raw();

  pick(songs: readonly Track[], album?: Ref): void {
    this.songs = songs;
    this.album = album;
  }
}

export const tagging = new Tagging();
