// The download being made now and whether the list changed, as the server pushes them over the
// event socket. Curators only, like the list itself.
import { api, type Push, type Schemas } from "./api/client";
import { changes } from "./changes.svelte";
import { curation } from "./curation.svelte";
import { must } from "./data";
import { arrived, downloadMark, type DownloadMark } from "./downloadMark";

type Now = Schemas["DownloadNowDto"];

class Downloading {
  now: Now | undefined = $state.raw();
  /** When `now` came, by this device's clock: `now.elapsed_ms` is as of then. */
  at = $state(0);
  /** The server's whole list, for the marks of songs, albums and playlists. */
  rows: readonly Schemas["DownloadDto"][] = $state.raw([]);
  /** The music folders can't be written: nothing would come of asking. */
  readOnly = $state(false);
  /** Asked for with a press the server hasn't answered yet: shown as on their way at once. */
  asked: ReadonlySet<string> = $state.raw(new Set());
  readonly #byId = $derived(new Map<string, Schemas["DownloadDto"]>(this.rows.map((r) => [r.recording, r])));
  /** Songs whose download waits or runs. */
  readonly going: ReadonlySet<string> = $derived(new Set([...this.asked, ...this.rows.filter((r) => r.state === "waiting" || r.state === "filed").map((r) => r.recording)]));
  /** Songs that came while this page is open: what a list read before said of them is old. */
  came: ReadonlySet<string> = $state.raw(new Set());
  #known = false;
  /** The readings of the list are counted: one that is answered late mustn't bring back what was. */
  #asks = 0;
  #answered = 0;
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
    if (!curation.adds) return;
    if (this.#reading) {
      this.#again = true;
      return;
    }
    this.#reading = true;
    this.#load();
  }

  /** Songs a press asks for: on their way until the list says so itself, or `sent` fails. */
  async asking<T>(songs: readonly string[], sent: Promise<T>): Promise<T> {
    this.asked = new Set([...this.asked, ...songs]);
    try {
      const answer = await sent;
      // It was asked for: a list that can't be read now is read at the next change.
      await this.#fetch().catch(() => undefined);
      return answer;
    } finally {
      const gone = new Set(songs);
      this.asked = new Set([...this.asked].filter((s) => !gone.has(s)));
    }
  }

  /** What the mark of this song says; `undefined`: nothing is on the way. */
  mark(song: string): DownloadMark | undefined {
    const now = this.now?.recording === song ? this.now : undefined;
    return downloadMark(this.#byId.get(song), now, this.asked.has(song));
  }

  async #fetch(): Promise<void> {
    const mine = ++this.#asks;
    const all = must(await api.GET("/api/downloads"));
    if (mine < this.#answered) return;
    this.#answered = mine;
    const came = this.#known ? arrived(this.rows, all.items) : [];
    this.#known = true;
    this.rows = all.items;
    this.readOnly = all.read_only;
    const again = this.going;
    if (came.length > 0 || [...this.came].some((r) => again.has(r))) {
      this.came = new Set([...[...this.came].filter((r) => !again.has(r)), ...came.map((r) => r.recording)]);
    }
    // The lists and pages that show them say so at once; the library's other news may wait half a minute.
    if (came.length > 0) changes.heard("library", { all: false, ids: new Set(came.map((r) => r.recording.toLowerCase())), files: true });
  }

  #load(): void {
    this.#fetch().catch(() => undefined).finally(() => {
      this.#reading = false;
      if (!this.#again) return;
      this.#again = false;
      this.read();
    });
  }
}

export const downloading = new Downloading();
