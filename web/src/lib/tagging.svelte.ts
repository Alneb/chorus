// The songs whose files' tags are to be edited together: picked in any list, shown under Tidy up.
import type { Track } from "./data";

class Tagging {
  songs: readonly Track[] = $state.raw([]);
}

export const tagging = new Tagging();
