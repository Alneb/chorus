// Music on its way from this computer or phone into the library: in pieces, so that a lost connection goes on where
// it was. It goes on while this page is open, whichever place is shown.
import { api, type Schemas } from "./api/client";
import { messageOf, must, Refused } from "./data";
import { count } from "./format";
import { notices } from "./notices.svelte";
import { opened, sorted, type Chosen, type Group } from "./uploads";
import type { Music } from "./zip";

/** Bytes sent at once (`PIECE` in chorus-wire). */
const PIECE = 1024 * 1024;
/** Songs sent beside each other. */
const LANES = 2;
/** How long it waits when the server can't be reached, longer each time; then as long as the last. */
const WAITS = [1, 2, 5, 10, 20, 30, 60, 60, 60, 60];

export type State = "waiting" | Schemas["UploadState"] | "failed";

export class Sending {
  readonly file: Music;
  at = $state(0);
  state: State = $state("waiting");
  why: string | undefined = $state();
  constructor(file: Music) {
    this.file = file;
  }
}

/** One without a way to be taken is a file. */
const asBlob = (m: Music): Blob => {
  if (m instanceof Blob) return m;
  throw new Error("This file can’t be read any more.");
};
const pause = (s: number): Promise<void> => new Promise((ok) => { setTimeout(ok, s * 1000); });
/** The server said no, and would again. */
const isNo = (e: unknown): e is Refused => e instanceof Refused && e.status >= 400 && e.status < 500 && e.status !== 408 && e.status !== 429;

class Uploading {
  /** Every song chosen since the list was cleared. */
  songs: readonly Sending[] = $state.raw([]);
  /** What goes beside each song, once that is there. */
  readonly #beside = new Map<Sending, Music[]>();
  #lanes = 0;

  readonly going = $derived(this.songs.filter((s) => s.state === "waiting" || s.state === "sending"));
  readonly failed = $derived(this.songs.filter((s) => s.state === "failed"));
  readonly bytes = $derived(this.songs.reduce((n, s) => n + s.file.size, 0));
  readonly sent = $derived(this.songs.reduce((n, s) => n + (s.state === "waiting" || s.state === "sending" ? s.at : s.file.size), 0));

  /** Send these; answers whether any is music. */
  async add(chosen: readonly Chosen[]): Promise<boolean> {
    const { files, why } = await opened(chosen);
    const { groups, left } = sorted(files);
    if (groups.length === 0) {
      notices.say(why ?? (chosen.length === 0 ? "Nothing was chosen." : "There is no music in there that chorus can read."));
      return false;
    }
    if (this.going.length === 0) this.clear();
    this.songs = [...this.songs, ...groups.flatMap((g) => this.#group(g))];
    if (why !== undefined) notices.say(why);
    else if (left > 0) notices.say(`${count(left, "other file")} left out`);
    this.#start();
    return true;
  }

  #group(g: Group): Sending[] {
    return g.songs.map((file) => {
      const it = new Sending(file);
      const beside = g.beside.filter((b) => b.song === file).map((b) => b.file);
      if (beside.length > 0) this.#beside.set(it, beside);
      return it;
    });
  }

  again(): void {
    for (const s of this.failed) Object.assign(s, { state: "waiting", why: undefined, at: 0 });
    this.#start();
  }

  /** Stop what is on its way, each when its piece is there; what is in the library stays. */
  stop(): void {
    this.songs = this.songs.filter((s) => s.state !== "waiting" && s.state !== "sending");
  }

  /** Forget what came to an end. */
  clear(): void {
    this.songs = this.going;
    for (const s of this.#beside.keys()) if (!this.songs.includes(s)) this.#beside.delete(s);
  }

  async #giveUp(id: number): Promise<void> {
    // It may just have ended, or the server is away and forgets it by itself.
    await api.DELETE("/api/uploads/{id}", { params: { path: { id } } }).catch(() => undefined);
  }

  #start(): void {
    while (this.#lanes < LANES && this.songs.some((s) => s.state === "waiting")) {
      this.#lanes++;
      void this.#lane();
    }
  }

  async #lane(): Promise<void> {
    for (;;) {
      const next = this.songs.find((s) => s.state === "waiting");
      if (next === undefined) break;
      next.state = "sending";
      await this.#song(next);
    }
    this.#lanes--;
    if (this.#lanes === 0) this.#end();
  }

  #end(): void {
    const n = (state: State): number => this.songs.filter((s) => s.state === state).length;
    const [added, here, failed] = [n("added"), n("here"), n("failed")];
    if (added + here + failed === 0) return;
    notices.say([added > 0 ? `${count(added, "song")} added` : "", here > 0 ? `${here.toLocaleString()} already here` : "", failed > 0 ? `${failed.toLocaleString()} failed` : ""].filter((x) => x !== "").join(" · "));
  }

  async #song(s: Sending): Promise<void> {
    try {
      const done = await this.#send(s.file, undefined, (up) => {
        s.at = up.at;
        return this.songs.includes(s);
      });
      if (done === undefined) return;
      for (const file of this.#beside.get(s) ?? []) {
        // A cover that isn't one is no reason to say the song failed.
        await this.#send(file, done.id, () => true).catch(() => undefined);
      }
      s.state = done.state;
    } catch (e) {
      s.why = messageOf(e);
      s.state = "failed";
    }
  }

  /** Send one file to its end. `told` hears how far it is, and says whether to go on; `undefined`: it was stopped. */
  async #send(file: Music, beside: number | undefined, told: (up: Schemas["UploadDto"]) => boolean): Promise<Schemas["UploadDto"] | undefined> {
    const begin = async (): Promise<Schemas["UploadDto"]> => must(await api.POST("/api/uploads", { body: { name: file.name, size: file.size, ...(beside === undefined ? {} : { beside }) } }));
    let up = await this.#patient(begin);
    let bytes: Blob | undefined;
    let anew = 0;
    while (up.state === "sending") {
      if (!told(up)) {
        await this.#giveUp(up.id);
        return undefined;
      }
      const { id, at } = up;
      bytes ??= file.take === undefined ? undefined : await file.take();
      const piece = (bytes ?? asBlob(file)).slice(at, at + PIECE);
      try {
        up = await this.#patient(async () => must(await api.POST("/api/uploads/{id}", {
          params: { path: { id }, query: { from: at } }, body: "", bodySerializer: () => piece, headers: { "Content-Type": "application/octet-stream" },
        })));
      } catch (e) {
        // The server started again: from the beginning, but not for ever.
        if (!(e instanceof Refused) || e.status !== 404 || anew++ >= 3) throw e;
        up = await this.#patient(begin);
      }
    }
    told(up);
    return up;
  }

  /** Ask once more when the server can't be reached: a piece that is there already does nothing. */
  async #patient<T>(ask: () => Promise<T>): Promise<T> {
    for (let asked = 0; ; asked++) {
      try {
        return await ask();
      } catch (e) {
        // One that answers with an error may always do so; one that doesn't answer comes back some time.
        const wait = WAITS[asked] ?? (e instanceof Refused ? undefined : WAITS.at(-1));
        if (isNo(e) || wait === undefined) throw e;
        await pause(wait);
      }
    }
  }
}

export const uploading = new Uploading();

// Whichever page is shown: closing it would end what is on its way.
window.addEventListener("beforeunload", (e) => { if (uploading.going.length > 0) e.preventDefault(); });
