// Songs copied from any list, to paste into a playlist or the queue. Their names and artists go to the
// system's clipboard as text; the songs themselves wait here, until something else is copied.
import { copyText } from "./copied";
import type { Track } from "./data";
import { count } from "./format";
import { notices } from "./notices.svelte";

class Clip {
  tracks: readonly Track[] = $state.raw([]);

  copy(tracks: readonly Track[]): void {
    if (tracks.length === 0) return;
    this.tracks = [...tracks];
    const text = tracks.map((t) => `${t.title} – ${t.artist}`).join("\n");
    // Pasting here works without the system's clipboard, which a page may be refused.
    void copyText(text).catch(() => undefined);
    notices.say(`Copied ${count(tracks.length, "song")}. Paste in a playlist or the queue.`);
  }
}

export const clip = new Clip();
