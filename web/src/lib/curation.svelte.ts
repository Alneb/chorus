// What the event socket tells curators: how many questions are open, and how far a scan is.
import type { Schemas } from "./api/client";

class Curation {
  /** Whether the signed-in user may correct the library. */
  allowed = $state(false);
  /** Whether they may put songs in the library as files: who corrects it, and who has a library of their own. */
  adds = $state(false);
  /** `undefined` until the server has said. */
  #open: number | undefined = $state();
  /** Questions put off with "Not now", until the page is opened anew. */
  later: Schemas["ReviewUid"][] = $state.raw([]);
  scan: Schemas["ScanProgress"] | null = $state.raw(null);
  /** Counts the scans that ended, so a page can read the result. */
  scans = $state(0);

  get known(): boolean {
    return this.#open !== undefined;
  }
  get open(): number {
    return this.#open ?? 0;
  }
  set open(n: number) {
    this.#open = n;
  }

  scanning(progress: Schemas["ScanProgress"] | null): void {
    if (progress === null && this.scan !== null) this.scans++;
    this.scan = progress;
  }
}

export const curation = new Curation();
