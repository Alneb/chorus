// The download being made now and whether the list changed, as the server pushes them over the
// event socket (docs/REFACTOR-downloads-live.md). Curators only, like the list itself.
import type { Push, Schemas } from "./api/client";

type Now = Schemas["DownloadNowDto"];

class Downloading {
  now: Now | undefined = $state.raw();
  /** When `now` came, by this device's clock: `now.elapsed_ms` is as of then. */
  at = $state(0);
  /** Counts the changes of the list: the page reads it again. */
  list = $state(0);

  heard(push: Extract<Push, { type: "downloads" }>): void {
    this.now = push.now ?? undefined;
    this.at = Date.now();
    if (push.changed) this.list++;
  }

  /** The socket is new: what happened while there was none is read again. */
  connected(): void {
    this.now = undefined;
    this.list++;
  }
}

export const downloading = new Downloading();
