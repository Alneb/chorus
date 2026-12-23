// The radio the queue is playing (docs/design/RADIO.md): the server keeps it going; here is what it is around, its
// controls, and why each song comes.
import { api, type Schemas } from "./api/client";
import { must } from "./data";

export type Controls = Schemas["Controls"];
type Radio = Schemas["RadioDto"];
type Entry = Schemas["EntryId"];

/** The controls, and what each end of them means. */
export const CONTROLS = [
  { key: "wander", name: "How far it goes", low: "Stays close", high: "Wanders off" },
  { key: "fresh", name: "How much is new", low: "Music I know", high: "New to me" },
  { key: "language", name: "Language", low: "Any language", high: "The same" },
] as const satisfies readonly { key: keyof Controls; name: string; low: string; high: string }[];

class RadioState {
  now: Radio | undefined = $state.raw();
  /** While a control is being turned, what it says; the server's answer comes later. */
  #turned: Controls | undefined = $state.raw();
  #asked = 0;
  #wait: ReturnType<typeof setTimeout> | undefined;

  readonly controls = $derived(this.#turned ?? this.now?.controls);
  readonly #why = $derived(new Map((this.now?.songs ?? []).map((s) => [s.entry, s])));

  /** Read what the queue is. Only the last answer counts. */
  async read(): Promise<void> {
    const mine = ++this.#asked;
    const got = await api.GET("/api/radio").catch(() => undefined);
    if (mine === this.#asked && got?.data !== undefined) this.now = got.data.radio ?? undefined;
  }

  /** Turn one control: the songs after the next three follow it once it is let be. */
  turn(key: keyof Controls, to: number): void {
    const was = this.controls;
    if (was === undefined) return;
    this.#turned = { ...was, [key]: to };
    clearTimeout(this.#wait);
    this.#wait = setTimeout(() => void this.#send(), 350);
  }

  async #send(): Promise<void> {
    const body = this.#turned;
    if (body === undefined) return;
    const mine = ++this.#asked;
    try {
      const { radio } = must(await api.PUT("/api/radio", { body }));
      if (mine === this.#asked) this.now = radio ?? undefined;
    } finally {
      if (this.#turned === body) this.#turned = undefined;
    }
  }

  async stop(): Promise<void> {
    this.#asked++;
    const { radio } = must(await api.DELETE("/api/radio"));
    this.now = radio ?? undefined;
  }

  /** Why this song comes, in a few words. */
  why(entry: Entry): string | undefined {
    const s = this.#why.get(entry);
    if (s === undefined) return undefined;
    if (s.why.kind === "back") return "back again";
    return `near ${s.why.from}`;
  }

  /** Whether what one hears and skips may still change it for another song. */
  open(entry: Entry): boolean {
    return this.#why.get(entry)?.fixed === false;
  }

  /** Whether it is a song the user never played, by somebody they don't know. */
  fresh(entry: Entry): boolean {
    return this.#why.get(entry)?.known === "new";
  }
}

export const radio = new RadioState();
