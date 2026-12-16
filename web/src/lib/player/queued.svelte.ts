// What both players show of the queue they follow.
import type { Schemas } from "../api/client";
import { sections } from "./queue";
import type { EntryId, Repeat, Shuffler, TrackId } from "./types";

export abstract class Queued {
  protected queue: Schemas["QueueDto"] | undefined = $state.raw();
  readonly #cut = $derived(sections(this.queue));
  queued = $derived(this.#cut.queued);
  following = $derived(this.#cut.following);
  again = $derived(this.#cut.again);
  played = $derived(this.#cut.played);
  shuffled = $derived(this.#cut.shuffled);
  repeat: Repeat = $derived(this.#cut.repeat);
  /** The entry a song has in the list. */
  protected entryOf(track: TrackId): EntryId | undefined {
    return this.queue?.entries.find((e) => e.track === track)?.id;
  }
  shuffler: Shuffler = $state("spread");
}
