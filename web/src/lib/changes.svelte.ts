// Grows when the library, playlists or listens change on the server: pages reload on it.
import { EVERYTHING, forget, type Changed } from "./data";

class Changes {
  library = $state(0);
  playlists = $state(0);
  history = $state(0);
  /** A song was loved, hated or neither any more, here or on another device: the list of loved songs is another. */
  likes = $state(0);
  /** What the server wants somebody to know (ui/Alerts). */
  alerts = $state(0);
  /** Changes made on this page only: a form reloads for these, never under somebody typing. */
  own = $state(0);

  /** Drop what was kept of one kind, and have the pages that show it ask again. */
  saw(kind: "library" | "playlists" | "history"): void {
    this.heard(kind);
    this.own++;
  }

  /** The same for what the server told: somebody else, or its own work in the background. */
  heard(kind: "library" | "playlists" | "history", changed: Changed = EVERYTHING): void {
    const dropped = forget(kind, changed);
    // A playlist shows songs of the library: an open one with a changed song is asked for again.
    if (kind === "library" && forget("playlists", changed)) this.playlists++;
    // Songs measured in the background concern a page only when it shows one of them.
    if (!changed.all && changed.files === true && !dropped) return;
    this[kind]++;
  }
}

export const changes = new Changes();
