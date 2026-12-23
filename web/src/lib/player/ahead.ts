// The next song, loaded while this one still plays.
import { track as fetchTrack, type Track } from "../data";
import { source, type Deck } from "./deck";
import { PREPARES } from "./onward";
import type { EntryId, QueueEntry } from "./types";

export class Ahead {
  readonly #deck: Deck;
  #ready: { entry: EntryId; track: Track } | undefined;
  /** Loading this entry ahead failed so often. */
  #failed: { entry: EntryId | undefined; times: number } | undefined;
  /** The entry whose facts are being fetched. */
  #asking: EntryId | undefined;

  constructor(deck: Deck) {
    this.#deck = deck;
  }

  failed(): void {
    const entry = this.#ready?.entry;
    this.#failed = { entry, times: (this.#failed?.entry === entry ? (this.#failed?.times ?? 0) : 0) + 1 };
  }

  /** The song of this entry, once it can start at once. */
  ready(entry: EntryId): Track | undefined {
    if (this.#ready?.entry !== entry) return undefined;
    const { track } = this.#ready;
    return this.#deck.ready(source(track)) ? track : undefined;
  }

  /** `still`: the entry that comes next once its facts are here, as the queue may have been edited meanwhile. */
  async prepare(next: QueueEntry, still: () => EntryId | undefined): Promise<void> {
    const times = this.#failed?.entry === next.id ? this.#failed.times : 0;
    if (times >= PREPARES || this.#asking === next.id) return;
    this.#asking = next.id;
    const again = times > 0 && this.#ready?.entry === next.id && this.ready(next.id) === undefined;
    const track = await fetchTrack(next.track, again).catch(() => undefined);
    this.#asking = undefined;
    if (track === undefined || still() !== next.id) return;
    this.#ready = { entry: next.id, track };
    this.#deck.prepare(source(track));
  }
}
