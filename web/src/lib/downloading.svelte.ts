// The download being made now and whether the list changed, as the server pushes them over the
// event socket (docs/REFACTOR-downloads-live.md). Curators only, like the list itself.
import { api, type Push, type Schemas } from "./api/client";
import { curation } from "./curation.svelte";
import { must } from "./data";

type Now = Schemas["DownloadNowDto"];

class Downloading {
  now: Now | undefined = $state.raw();
  /** When `now` came, by this device's clock: `now.elapsed_ms` is as of then. */
  at = $state(0);
  /** The server's whole list, for the marks of songs, albums and playlists. */
  rows: readonly Schemas["DownloadDto"][] = $state.raw([]);
  /** The music folders can't be written: nothing would come of asking. */
  readOnly = $state(false);
  /** Songs whose download waits or runs. */
  readonly going: ReadonlySet<string> = $derived(new Set(this.rows.filter((r) => r.state === "waiting" || r.state === "filed").map((r) => r.recording)));
  #reading = false;
  #again = false;
  /** Counts the changes of the list: the page reads it again. */
  list = $state(0);

  heard(push: Extract<Push, { type: "downloads" }>): void {
    this.now = push.now ?? undefined;
    this.at = Date.now();
    if (push.changed) {
      this.list++;
      this.read();
    }
  }

  /** The socket is new: what happened while there was none is read again. */
  connected(): void {
    this.now = undefined;
    this.list++;
    this.read();
  }

  /** Read the list again; changes while it is read are read once more after it. */
  read(): void {
    if (!curation.allowed) return;
    if (this.#reading) {
      this.#again = true;
      return;
    }
    this.#reading = true;
    api.GET("/api/downloads").then((got) => {
      const all = must(got);
      this.rows = all.items;
      this.readOnly = all.read_only;
    }).catch(() => undefined).finally(() => {
      this.#reading = false;
      if (!this.#again) return;
      this.#again = false;
      this.read();
    });
  }
}

export const downloading = new Downloading();
