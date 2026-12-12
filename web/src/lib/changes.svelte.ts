// Grows when the library, playlists or listens change on the server: pages reload on it.
import { forget } from "./data";

class Changes {
  library = $state(0);
  playlists = $state(0);
  history = $state(0);

  /** Drop what was kept of one kind, and have the pages that show it ask again. */
  saw(kind: "library" | "playlists" | "history"): void {
    forget(kind);
    this[kind]++;
  }
}

export const changes = new Changes();
