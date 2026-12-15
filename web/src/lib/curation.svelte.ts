// What the event socket tells curators: how many questions are open, and how far a scan is.
import type { Schemas } from "./api/client";

class Curation {
  /** Whether the signed-in user may correct the library. */
  allowed = $state(false);
  open = $state(0);
  /** Questions put off with "Not now", until the page is opened anew. */
  later: Schemas["ReviewUid"][] = $state.raw([]);
  scan: Schemas["ScanProgress"] | null = $state.raw(null);
  /** Counts the scans that ended, so a page can read the result. */
  scans = $state(0);

  scanning(progress: Schemas["ScanProgress"] | null): void {
    if (progress === null && this.scan !== null) this.scans++;
    this.scan = progress;
  }
}

export const curation = new Curation();
